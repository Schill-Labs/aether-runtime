//! Pure-Rust benchmark preflight, retained-evidence audit, image comparison, and
//! FrameGen quality CLI (`preflight`, `audit-retained`, `compare`, `fg-quality`).
//! Zero external runtime dependencies — replaces the Python host tooling with native speed.

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const CONTRACT: &str = "aether.render-match/1";
const RECEIPT: &str = "aether.render-run/1";
const OBSERVATION: &str = "aether.render-observation/1";

const GROUPS: &[(&str, &[&str])] = &[
    (
        "workload",
        &[
            "warmup_ticks",
            "measured_ticks",
            "frame_ids_sha256",
            "simulation_hz",
            "camera_path_sha256",
            "camera_projection_sha256",
            "scene_state_sha256",
        ],
    ),
    (
        "assets",
        &[
            "geometry_sha256",
            "transforms_sha256",
            "triangle_count",
            "texture_texels_sha256",
            "material_parameters_sha256",
            "texture_sampling_sha256",
            "lod_policy_sha256",
        ],
    ),
    (
        "lighting",
        &["environment", "direct_lights", "ambient_lights", "sky_background"],
    ),
    (
        "color",
        &[
            "working_primaries",
            "working_transfer",
            "output_primaries",
            "output_transfer",
            "reference_white_nits",
            "exposure",
        ],
    ),
    (
        "targets",
        &[
            "render_px",
            "output_px",
            "render_scale",
            "dynamic_resolution",
            "depth_format",
            "scene_color_format",
        ],
    ),
    (
        "device",
        &["os_build", "adapter_id", "driver_version", "display_mode"],
    ),
    (
        "image",
        &[
            "capture_ticks",
            "dimensions_px",
            "stage",
            "channels",
            "pixel_format",
            "alpha_mode",
            "orientation",
            "color_space",
        ],
    ),
    (
        "presentation",
        &[
            "mode",
            "entry",
            "exit",
            "compositor",
            "vsync",
            "refresh_hz",
            "limiter_hz",
            "buffer_count",
        ],
    ),
    (
        "timing",
        &[
            "domain",
            "begin",
            "end",
            "queue_coverage",
            "presentation_included",
            "unit",
            "frame_ids_sha256",
            "valid_ticks",
            "instrumentation_state",
        ],
    ),
];

const EFFECTS: &[&str] = &[
    "direct_shadows",
    "environment_visibility",
    "ambient_occlusion",
    "diffuse_gi",
    "specular_ibl",
    "scene_reflections",
    "ray_tracing",
    "decals",
    "transparency",
    "subsurface_scattering",
    "volumetric_lighting",
    "fog",
    "anti_aliasing",
    "spatial_upscaling",
    "temporal_upscaling",
    "frame_generation",
    "exposure_adaptation",
    "tone_mapping",
    "color_grading",
    "bloom",
    "glare",
    "lens_flares",
    "motion_blur",
    "depth_of_field",
    "film_grain",
    "vignette",
    "chromatic_aberration",
    "distortion",
    "sharpening",
    "dithering",
];

const ROLES: &[(&str, &[&str])] = &[
    (
        "state",
        &["workload", "assets", "lighting", "color", "targets", "device", "effects"],
    ),
    ("image", &["image"]),
    ("presentation", &["presentation"]),
    ("timing", &["timing"]),
];

// ---------------------------------------------------------------------------
// Common helpers (SHA-256, strict JSON parsing, canonical JSON serialization)
// ---------------------------------------------------------------------------

fn require(condition: bool, message: impl Into<String>) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(sha256_bytes(&bytes))
}

fn is_digest(val: &Value) -> bool {
    val.as_str().is_some_and(|s| {
        s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_int(val: &Value) -> bool {
    val.as_i64().is_some() || val.as_u64().is_some()
}

fn as_i64_exact(val: &Value) -> Option<i64> {
    val.as_i64()
        .or_else(|| val.as_u64().and_then(|u| i64::try_from(u).ok()))
}

fn is_number(val: &Value) -> bool {
    match val {
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        _ => false,
    }
}

/// Reject duplicate object keys in JSON text before handing to `serde_json`.
fn check_no_duplicate_json_keys(src: &str) -> Result<(), String> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<(bool, HashSet<String>)> = Vec::new();
    let mut expecting_key = false;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'{' => {
                stack.push((true, HashSet::new()));
                expecting_key = true;
                i += 1;
            }
            b'[' => {
                stack.push((false, HashSet::new()));
                expecting_key = false;
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                expecting_key = false;
                i += 1;
            }
            b',' => {
                expecting_key = stack.last().is_some_and(|(is_obj, _)| *is_obj);
                i += 1;
            }
            b':' => {
                expecting_key = false;
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                if expecting_key {
                    let key: String = serde_json::from_str(&src[start..i])
                        .map_err(|e| format!("invalid JSON key: {e}"))?;
                    if let Some((true, seen)) = stack.last_mut() {
                        if !seen.insert(key.clone()) {
                            return Err(format!("Duplicate JSON key {key}"));
                        }
                    }
                    expecting_key = false;
                }
            }
            _ => {
                expecting_key = false;
                i += 1;
            }
        }
    }
    Ok(())
}

fn read_json_strict(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    check_no_duplicate_json_keys(trimmed)?;
    serde_json::from_str(trimmed).map_err(|e| format!("{}: {e}", path.display()))
}

/// Canonical compact sorted-key JSON string matching Python `json.dumps(..., sort_keys=True, separators=(",", ":"))`.
fn json_text(val: &Value) -> String {
    match val {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap(),
        Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(json_text).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let mut sorted: Vec<(&String, &Value)> = map.iter().collect();
            sorted.sort_by_key(|(k, _)| *k);
            let items: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| format!("{}:{}", serde_json::to_string(k).unwrap(), json_text(v)))
                .collect();
            format!("{{{}}}", items.join(","))
        }
    }
}

fn format_py_list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|s| format!("'{s}'")).collect();
    format!("[{}]", quoted.join(", "))
}

fn check_keys<'a>(val: &'a Value, expected: &[&str], label: &str) -> Result<&'a Map<String, Value>, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| format!("{label} must be an object"))?;
    let exp_set: BTreeSet<&str> = expected.iter().copied().collect();
    let got_set: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
    let missing: Vec<String> = exp_set.difference(&got_set).map(|s| (*s).to_string()).collect();
    let extra: Vec<String> = got_set.difference(&exp_set).map(|s| (*s).to_string()).collect();
    require(
        missing.is_empty() && extra.is_empty(),
        format!(
            "{label} missing {}; unexpected {}",
            format_py_list(&missing),
            format_py_list(&extra)
        ),
    )?;
    Ok(obj)
}

fn filled(val: &Value) -> bool {
    match val {
        Value::Object(m) => m.values().all(filled),
        Value::Array(a) => a.iter().all(filled),
        Value::String(s) => {
            let t = s.trim();
            !t.is_empty()
                && !matches!(
                    t.to_ascii_lowercase().as_str(),
                    "undefined" | "unknown" | "unmeasured" | "unavailable" | "n/a" | "tbd"
                )
        }
        Value::Bool(_) => true,
        Value::Number(_) => is_number(val),
        Value::Null => false,
    }
}

// ---------------------------------------------------------------------------
// 1. Subcommand: preflight (exact port of scripts/bench-render-match/preflight.py)
// ---------------------------------------------------------------------------

fn validate_effect(val: &Value, label: &str) -> Result<(), String> {
    let obj = check_keys(val, &["enabled", "algorithm", "parameters"], label)?;
    let enabled = obj["enabled"]
        .as_bool()
        .ok_or_else(|| format!("{label}.enabled must be boolean"))?;
    let params = obj["parameters"]
        .as_object()
        .ok_or_else(|| format!("{label}.parameters must be an object"))?;
    if enabled {
        let alg = obj["algorithm"].as_str().unwrap_or("");
        require(
            !alg.trim().is_empty()
                && alg != "off"
                && filled(&obj["algorithm"])
                && !params.is_empty()
                && filled(&obj["parameters"]),
            format!("{label} requires a versioned algorithm and complete parameter signature"),
        )?;
    } else {
        require(
            obj["algorithm"].as_str() == Some("off") && params.is_empty(),
            format!("{label} must record off explicitly"),
        )?;
    }
    Ok(())
}

fn validate_facts(facts: &Value, label: &str) -> Result<(), String> {
    let mut top_keys: Vec<&str> = GROUPS.iter().map(|(g, _)| *g).collect();
    top_keys.push("effects");
    let obj = check_keys(facts, &top_keys, label)?;

    for (group, fields) in GROUPS {
        let gobj = check_keys(&obj[*group], fields, &format!("{label}.{group}"))?;
        for (field, value) in gobj {
            let path = format!("{label}.{group}.{field}");
            require(filled(value), format!("{path} requires an observed value"))?;
            if field.ends_with("_sha256") {
                require(is_digest(value), format!("{path} must be a SHA-256"))?;
            }
            if field.ends_with("_px") {
                let valid = value.as_array().is_some_and(|a| {
                    a.len() == 2 && a.iter().all(|v| as_i64_exact(v).is_some_and(|n| n > 0))
                });
                require(valid, format!("{path} has invalid dimensions"))?;
            }
            if matches!(
                field.as_str(),
                "dynamic_resolution" | "vsync" | "presentation_included"
            ) {
                require(value.is_boolean(), format!("{path} must be boolean"))?;
            }
        }
    }

    let effects = check_keys(&obj["effects"], EFFECTS, &format!("{label}.effects"))?;
    for (name, effect) in effects {
        validate_effect(effect, &format!("{label}.effects.{name}"))?;
    }

    let lighting = &obj["lighting"];
    validate_effect(&lighting["environment"], &format!("{label}.lighting.environment"))?;
    if lighting["environment"]["enabled"].as_bool() == Some(true) {
        let params = &lighting["environment"]["parameters"];
        for key in ["decoded_world_radiance_sha256", "basis_sha256", "sampler_sha256"] {
            require(
                params.get(key).is_some_and(is_digest),
                format!("{label}.lighting.environment.{key} must be a SHA-256"),
            )?;
        }
        require(
            params
                .get("multiplier")
                .is_some_and(|v| is_number(v) && v.as_f64().unwrap_or(0.0) > 0.0),
            format!("{label}.lighting.environment.multiplier needs positive linear intensity"),
        )?;
    }
    for grp in ["direct_lights", "ambient_lights"] {
        let list = lighting[grp]
            .as_array()
            .ok_or_else(|| format!("{label}.lighting.{grp} must be a list"))?;
        for light in list {
            validate_effect(light, &format!("{label}.lighting.{grp}"))?;
            require(
                light["enabled"].as_bool() == Some(true),
                format!("{label}.lighting.{grp} contains an inactive light"),
            )?;
        }
    }
    require(
        lighting["sky_background"]
            .as_object()
            .is_some_and(|m| !m.is_empty()),
        format!("{label}.lighting.sky_background requires the visible background signature"),
    )?;

    let workload = &obj["workload"];
    let warmup = as_i64_exact(&workload["warmup_ticks"]);
    require(
        warmup.is_some_and(|v| v >= 0),
        format!("{label} must record nonnegative warmup ticks"),
    )?;
    let measured = as_i64_exact(&workload["measured_ticks"]);
    require(
        measured.is_some_and(|v| v > 0),
        format!("{label} must record positive measured ticks"),
    )?;
    require(
        is_number(&workload["simulation_hz"])
            && workload["simulation_hz"].as_f64().unwrap_or(0.0) > 0.0,
        format!("{label} must record the simulation clock"),
    )?;
    require(
        as_i64_exact(&obj["assets"]["triangle_count"]).is_some_and(|v| v >= 0),
        format!("{label} must record the triangle count"),
    )?;
    require(
        obj["timing"]["frame_ids_sha256"] == workload["frame_ids_sha256"]
            && is_int(&obj["timing"]["valid_ticks"])
            && as_i64_exact(&obj["timing"]["valid_ticks"]) == measured,
        format!("{label} timestamps must cover exactly the measured simulation ticks"),
    )?;

    let image = &obj["image"];
    require(
        image["dimensions_px"] == obj["targets"]["output_px"],
        format!("{label} must read back the full output image"),
    )?;
    let ticks_arr = image["capture_ticks"]
        .as_array()
        .ok_or_else(|| format!("{label} must record the sorted image capture ticks"))?;
    let mut ticks_vec = Vec::with_capacity(ticks_arr.len());
    for t in ticks_arr {
        let Some(v) = as_i64_exact(t).filter(|&v| v >= 0) else {
            return Err(format!("{label} must record the sorted image capture ticks"));
        };
        ticks_vec.push(v);
    }
    let mut sorted_unique = ticks_vec.clone();
    sorted_unique.sort();
    sorted_unique.dedup();
    require(
        !ticks_vec.is_empty() && sorted_unique == ticks_vec,
        format!("{label} must record the sorted image capture ticks"),
    )?;

    let pfmt = image["pixel_format"].as_str().unwrap_or("");
    let channels_ok = image["channels"]
        .as_array()
        .is_some_and(|c| c == &[json!("R"), json!("G"), json!("B"), json!("A")]);
    require(
        matches!(pfmt, "rgba16f-le" | "rgba8unorm") && channels_ok,
        format!("{label} requires a canonical RGBA readback"),
    )?;
    require(
        is_number(&obj["color"]["reference_white_nits"])
            && obj["color"]["reference_white_nits"].as_f64().unwrap_or(0.0) > 0.0
            && is_number(&obj["color"]["exposure"])
            && obj["color"]["exposure"].as_f64().unwrap_or(0.0) > 0.0,
        format!("{label} must record reference white and exposure"),
    )?;
    require(
        obj["timing"]["queue_coverage"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        format!("{label} must name each measured queue"),
    )?;
    require(
        obj["timing"]["unit"].as_str() == Some("ns"),
        format!("{label} must normalize timestamps to nanoseconds"),
    )?;
    Ok(())
}

fn verify_artifact(root: &Path, entry: &Value, label: &str) -> Result<(PathBuf, String), String> {
    let obj = check_keys(entry, &["path", "sha256"], label)?;
    let rel_str = obj["path"].as_str().unwrap_or("");
    require(
        is_digest(&obj["sha256"]) && !rel_str.is_empty(),
        format!("{label} requires a relative path and SHA-256"),
    )?;
    let relative = Path::new(rel_str);
    let has_anchor = relative
        .components()
        .any(|c| matches!(c, Component::RootDir | Component::Prefix(_)));
    let canon_root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let candidate = root.join(relative);
    require(
        !has_anchor,
        format!("{label} escapes the evidence directory"),
    )?;
    let path = fs::canonicalize(&candidate)
        .map_err(|_| format!("{label} missing or empty: {rel_str}"))?;
    require(
        path.starts_with(&canon_root),
        format!("{label} escapes the evidence directory"),
    )?;
    let meta = fs::metadata(&path).map_err(|_| format!("{label} missing or empty: {rel_str}"))?;
    require(
        meta.is_file() && meta.len() > 0,
        format!("{label} missing or empty: {rel_str}"),
    )?;
    let observed = sha256_file(&path)?;
    require(
        observed == obj["sha256"].as_str().unwrap_or(""),
        format!("{label} SHA-256 mismatch: {rel_str}"),
    )?;
    Ok((path, observed))
}

fn payload_frames(path: &Path, run: &str, kind: &str) -> Result<Vec<Value>, String> {
    let record = read_json_strict(path)?;
    let obj = check_keys(&record, &["schema", "run_id", "frames"], &path.display().to_string())?;
    let expected_schema = format!("aether.render-{kind}/1");
    let frames = obj["frames"]
        .as_array()
        .ok_or_else(|| format!("{}: capture run or schema mismatch", path.display()))?;
    require(
        obj["schema"].as_str() == Some(expected_schema.as_str())
            && obj["run_id"].as_str() == Some(run),
        format!("{}: capture run or schema mismatch", path.display()),
    )?;
    Ok(frames.clone())
}

fn validate_payloads(paths: &HashMap<&str, PathBuf>, run: &str, facts: &Value) -> Result<(), String> {
    let timestamps = payload_frames(&paths["timing"], run, "timestamps")?;
    let mut ticks: Vec<i64> = Vec::with_capacity(timestamps.len());
    for frame in &timestamps {
        let f = check_keys(frame, &["tick", "start_ns", "end_ns"], "timestamp frame")?;
        let tick = as_i64_exact(&f["tick"]);
        let start = as_i64_exact(&f["start_ns"]);
        let end = as_i64_exact(&f["end_ns"]);
        require(
            matches!((tick, start, end), (Some(t), Some(s), Some(e)) if t >= 0 && 0 <= s && s < e),
            "Invalid per-tick hardware timestamp range",
        )?;
        ticks.push(tick.unwrap());
    }
    let tick_values = Value::Array(ticks.iter().map(|&t| json!(t)).collect());
    let expected_digest = sha256_bytes(json_text(&tick_values).as_bytes());
    let mut sorted_unique = ticks.clone();
    sorted_unique.sort();
    sorted_unique.dedup();
    require(
        ticks.len() as i64 == as_i64_exact(&facts["timing"]["valid_ticks"]).unwrap_or(-1)
            && sorted_unique == ticks
            && expected_digest == facts["timing"]["frame_ids_sha256"].as_str().unwrap_or(""),
        "Timestamp payload lacks the exact ordered measured ticks",
    )?;

    let present = &facts["presentation"];
    let p_frames = payload_frames(&paths["presentation"], run, "presentation")?;
    let mut p_ticks = Vec::with_capacity(p_frames.len());
    for frame in &p_frames {
        let f = check_keys(frame, &["tick", "entry", "exit"], "presentation frame")?;
        let tick = as_i64_exact(&f["tick"])
            .ok_or_else(|| "Observed presentation boundaries differ from the receipt".to_string())?;
        require(
            f["entry"] == present["entry"] && f["exit"] == present["exit"],
            "Observed presentation boundaries differ from the receipt",
        )?;
        p_ticks.push(tick);
    }
    require(
        p_ticks == ticks,
        "Presentation payload lacks the exact ordered measured ticks",
    )?;

    let image = &facts["image"];
    let tick_set: HashSet<i64> = ticks.iter().copied().collect();
    let cap_ticks = image["capture_ticks"].as_array().unwrap();
    for t in cap_ticks {
        require(
            tick_set.contains(&as_i64_exact(t).unwrap_or(-1)),
            "Readback tick is outside the timed set",
        )?;
    }
    let dims = image["dimensions_px"].as_array().unwrap();
    let width = dims[0].as_u64().unwrap();
    let height = dims[1].as_u64().unwrap();
    let bpp = if image["pixel_format"].as_str() == Some("rgba16f-le") {
        8u64
    } else {
        4u64
    };
    let expected_bytes = width * height * bpp * cap_ticks.len() as u64;
    let actual_bytes = fs::metadata(&paths["image"])
        .map_err(|e| e.to_string())?
        .len();
    require(
        actual_bytes == expected_bytes,
        "Readback byte count does not match the full-frame capture descriptor",
    )?;
    Ok(())
}

fn read_run(path: &Path) -> Result<(String, String, Value, HashSet<String>), String> {
    let receipt = read_json_strict(path)?;
    let path_str = path.display().to_string();
    require(
        receipt.is_object() && receipt.get("schema").and_then(Value::as_str) == Some(RECEIPT),
        format!("{path_str}: unsupported receipt; a legacy benchmark or launch log cannot prove render parity"),
    )?;
    let robj = check_keys(
        &receipt,
        &["schema", "run_id", "engine", "build_sha256", "observations"],
        &path_str,
    )?;
    let run = robj["run_id"].as_str().unwrap_or("").to_string();
    let engine = robj["engine"].as_str().unwrap_or("").to_string();
    let build = robj["build_sha256"].as_str().unwrap_or("").to_string();
    require(
        !run.trim().is_empty() && !engine.trim().is_empty() && is_digest(&robj["build_sha256"]),
        format!("{path_str}: missing capture identity"),
    )?;
    let role_names: Vec<&str> = ROLES.iter().map(|(r, _)| *r).collect();
    let obs = check_keys(&robj["observations"], &role_names, "observations")?;

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut facts_map = Map::new();
    let mut artifacts = HashSet::new();
    let mut payloads: HashMap<&str, PathBuf> = HashMap::new();

    for (role, groups) in ROLES {
        let label = format!("{engine}.{role}");
        let (location, _) = verify_artifact(parent, &obs[*role], &label)?;
        let record = read_json_strict(&location)?;
        let rec = check_keys(
            &record,
            &["schema", "run_id", "engine", "build_sha256", "role", "facts", "payload"],
            &label,
        )?;
        require(
            rec["schema"].as_str() == Some(OBSERVATION)
                && rec["run_id"].as_str() == Some(run.as_str())
                && rec["engine"].as_str() == Some(engine.as_str())
                && rec["build_sha256"].as_str() == Some(build.as_str())
                && rec["role"].as_str() == Some(*role),
            format!("{label} belongs to another run or role"),
        )?;
        let f = check_keys(&rec["facts"], groups, &format!("{label}.facts"))?;
        for (k, v) in f {
            facts_map.insert(k.clone(), v.clone());
        }
        let (payload, sha) = verify_artifact(parent, &rec["payload"], &format!("{label}.payload"))?;
        require(
            payload != location && !artifacts.contains(&sha),
            format!("{label} must reference distinct raw capture evidence"),
        )?;
        if *role != "image" {
            artifacts.insert(sha);
        }
        payloads.insert(role, payload);
    }

    let facts = Value::Object(facts_map);
    validate_facts(&facts, &engine)?;
    validate_payloads(&payloads, &run, &facts)?;
    Ok((run, engine, facts, artifacts))
}

fn collect_mismatches(expected: &Value, actual: &Value, path: &str, out: &mut Vec<String>) {
    if let (Some(em), Some(am)) = (expected.as_object(), actual.as_object()) {
        let ekeys: BTreeSet<&String> = em.keys().collect();
        let akeys: BTreeSet<&String> = am.keys().collect();
        if ekeys == akeys {
            for k in em.keys() {
                let next = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                collect_mismatches(&em[k], &am[k], &next, out);
            }
            return;
        }
    }
    let et = json_text(expected);
    let at = json_text(actual);
    if et != at {
        out.push(format!("{path}: expected {et}, observed {at}"));
    }
}

pub fn run_preflight(contract_path: &Path, left_path: &Path, right_path: &Path) -> Result<Value, String> {
    let contract = read_json_strict(contract_path)?;
    let cobj = check_keys(&contract, &["schema", "facts"], "contract")?;
    require(
        cobj["schema"].as_str() == Some(CONTRACT),
        "Unsupported comparison contract",
    )?;
    validate_facts(&cobj["facts"], "contract")?;

    let mut runs = Vec::new();
    let mut errors = Vec::new();
    for path in [left_path, right_path] {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        match read_run(&resolved) {
            Ok(r) => runs.push(r),
            Err(e) => errors.push(e),
        }
    }
    for (_, engine, facts, _) in &runs {
        let mut diff = Vec::new();
        collect_mismatches(&cobj["facts"], facts, "", &mut diff);
        for item in diff {
            errors.push(format!("{engine}: {item}"));
        }
    }
    if runs.len() == 2 {
        let (left, right) = (&runs[0], &runs[1]);
        let shared = !left.3.is_disjoint(&right.3);
        if left.0 == right.0 || shared {
            errors.push("The two runs must provide independent observations and raw capture evidence".into());
        }
    }
    let run_ids: Vec<&str> = runs.iter().map(|r| r.0.as_str()).collect();
    Ok(json!({
        "eligible": errors.is_empty(),
        "runs": run_ids,
        "errors": errors,
    }))
}

// ---------------------------------------------------------------------------
// 2. Subcommand: audit-retained (exact port of scripts/bench-render-match/audit_retained.py)
// ---------------------------------------------------------------------------

const SHARED_DIFFERENCES: &[&str] = &[
    "Aether's spatial SMAA and Unreal's steady-state temporal TAA use different resolve and history.",
    "Hardware Lumen diffuse GI and reflections run in Unreal. Aether uses environment and local-light approximations.",
    "Aether's ACESFilmic/sRGB display and Unreal's stock display pipeline lack identical transfer/readback evidence.",
    "Browser rAF/WebGL query wraps renderer.render; UE Insights GPU Graphics0 outer Frame spans different work.",
    "Aether submits a WebGL canvas to headless Chromium; UE uses -RenderOffscreen. No common compositor or swapchain boundary.",
    "The records lack identical per-tick image target, pose/projection readback, and timer-domain evidence.",
    "Texture source identity does not prove equal decoded mips, filtering, tangent reconstruction or alpha cutoffs.",
];

const STUDIO_DIFFERENCES: &[&str] = &[
    "Aether reads the HDRI with an authored ground visibility map and local probe; UE uses a rotated Skylight cubemap and Lumen. The decoded directional radiance and filtering were not recorded in both runtimes.",
    "The environment-only Studio has no analytical sun or fill. The receipts have no strict observed lighting inventory or identical display transform.",
];

const SPONZA_DIFFERENCES: &[&str] = &[
    "Aether courtyard generated LDR sRGB environment and the UE RGBE derivative have distinct storage, projection and filtering. Common decoded world-space radiance is unproven.",
    "Both author sun and fill cues; Aether also uses ambient and hemisphere lights. UE has no equivalent light terms in the saved assembly.",
    "Aether balanced enables VSM shadows and bloom and uses courtyard fog. UE records ShadowDepths and Lumen; bloom is configured off and the Aether fog is absent from the assembly.",
];

fn png_extent(path: &Path) -> Result<[u32; 2], String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    require(
        bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR",
        format!("Not a PNG: {}", path.display()),
    )?;
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    Ok([w, h])
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn trace_scopes(path: &Path) -> Result<BTreeMap<String, usize>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let mut lines = text.lines();
    let header_line = lines
        .next()
        .ok_or_else(|| format!("{}: empty CSV", path.display()))?;
    let headers = parse_csv_row(header_line);
    let col = |name: &str| {
        headers
            .iter()
            .position(|h| h == name)
            .ok_or_else(|| format!("{}: missing CSV column {name}", path.display()))
    };
    let idx_thread = col("ThreadId")?;
    let idx_timer = col("TimerName")?;
    let idx_depth = col("Depth")?;

    let mut scopes: BTreeMap<String, usize> = BTreeMap::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let row = parse_csv_row(line);
        let thread = row.get(idx_thread).map(String::as_str).unwrap_or("");
        require(thread == "65536", format!("{}: non-Graphics0 event", path.display()))?;
        let name = row.get(idx_timer).map(String::as_str).unwrap_or("");
        let depth = row.get(idx_depth).map(String::as_str).unwrap_or("");
        if matches!(
            name,
            "TAA"
                | "TemporalSuperResolution"
                | "LumenScreenProbeGather"
                | "LumenReflections"
                | "ShadowDepths"
                | "PostProcessing"
        ) || (name == "Frame" && depth == "0")
        {
            *scopes.entry(name.to_string()).or_insert(0) += 1;
        }
    }
    for req in [
        "Frame",
        "TAA",
        "LumenReflections",
        "LumenScreenProbeGather",
        "PostProcessing",
    ] {
        require(
            scopes.get(req).copied().unwrap_or(0) > 30,
            format!("{}: missing steady-state Lumen or native TAA scopes", path.display()),
        )?;
    }
    Ok(scopes)
}

fn extract_last_echoed_cvars(log: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let targets = ["r.AntiAliasingMethod", "r.BloomQuality", "r.VSync"];
    let bytes = log.as_bytes();
    for key in targets {
        let needle = format!("{key} = \"");
        let mut search_from = 0usize;
        while let Some(rel) = log[search_from..].find(&needle) {
            let start = search_from + rel;
            let boundary_ok =
                start == 0 || (!bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_');
            let val_start = start + needle.len();
            if boundary_ok {
                if let Some(end_rel) = log[val_start..].find('"') {
                    out.insert(key.to_string(), log[val_start..val_start + end_rel].to_string());
                }
            }
            search_from = val_start;
        }
    }
    out
}

fn rel_posix(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn json_eq_numeric(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(xs), Value::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| json_eq_numeric(x, y))
        }
        (Value::Object(xm), Value::Object(ym)) => {
            xm.len() == ym.len()
                && xm
                    .iter()
                    .all(|(k, xv)| ym.get(k).is_some_and(|yv| json_eq_numeric(xv, yv)))
        }
        _ => a == b,
    }
}

fn audit_capture(root: &Path, scene: &str) -> Result<Value, String> {
    let (browser_rel, ue, tag, png_name, scope_file, level, scene_diffs) = match scene {
        "studio" => (
            "photoreal-studio/studio-local-lighting-release/frame-timings/browser-benchmark.json",
            "unreal-photoreal-three-resolution",
            "1080p",
            "1080p.png",
            "studio-graphics-scope-audit.csv",
            "/Game/Studio/LanternStudio",
            STUDIO_DIFFERENCES,
        ),
        "sponza" => (
            "photoreal-studio/sponza-traversal-daylight/browser-benchmark.json",
            "unreal-sponza-traversal",
            "timing",
            "sponza-1080p.png",
            "graphics-scope-audit.csv",
            "/Game/Sponza/Traversal",
            SPONZA_DIFFERENCES,
        ),
        _ => return Err(format!("unknown scene {scene}")),
    };

    let browser = root.join(browser_rel);
    let receipt = read_json_strict(&browser)?;
    let scenarios = receipt["scenarios"]
        .as_array()
        .ok_or("missing scenarios array")?;
    let matching: Vec<&Value> = scenarios
        .iter()
        .filter(|item| item["canvas_px"] == json!([1920, 1080]))
        .collect();
    require(matching.len() == 1, format!("expected exactly one 1920x1080 scenario for {scene}"))?;
    let selected = matching[0];
    let browser_png = browser
        .parent()
        .unwrap()
        .join(selected["capture"].as_str().ok_or("missing capture path")?);

    let log_file = root.join(ue).join("Logs").join(format!("{tag}-game.log"));
    let log_bytes = fs::read(&log_file).map_err(|e| format!("{}: {e}", log_file.display()))?;
    let log = String::from_utf8_lossy(&log_bytes);
    let load_map = format!("LoadMap: {level}");
    let expected = [
        "-RenderOffscreen",
        load_map.as_str(),
        "r.Lumen.HardwareRayTracing:1",
        "r.ScreenPercentage = \"100\"",
        "r.DynamicRes.OperationMode = \"0\"",
        "r.AntiAliasingMethod = \"2\"",
    ];
    for marker in expected {
        require(
            log.contains(marker),
            format!("{}: missing {marker}", log_file.display()),
        )?;
    }
    let later = extract_last_echoed_cvars(&log);
    let ue_png = root.join(ue).join("Images").join(png_name);
    let trace = root.join("unreal-sponza-traversal").join("Logs").join(scope_file);

    let mut source_sha256 = BTreeMap::new();
    for p in [&browser, &browser_png, &log_file, &ue_png, &trace] {
        source_sha256.insert(rel_posix(root, p), sha256_file(p)?);
    }

    let mut diffs: Vec<&str> = Vec::with_capacity(SHARED_DIFFERENCES.len() + scene_diffs.len());
    diffs.extend_from_slice(SHARED_DIFFERENCES);
    diffs.extend_from_slice(scene_diffs);

    let mut report = json!({
        "eligible": false,
        "aether": {
            "browser": receipt["browser"],
            "headed": receipt["headed"],
            "scene": selected["scene"],
            "tier": selected["tier"],
            "adapter": selected["gpu"],
            "canvas_px": selected["canvas_px"],
            "composer_px": selected["composer_px"],
            "image_px": png_extent(&browser_png)?,
            "warmup_ticks": receipt["warmup_frames"],
            "sample_ticks": receipt["measured_frames"],
            "timer_status": selected["gpu_timer_status"],
            "harness_revision": receipt["harness_revision"],
        },
        "unreal": {
            "image_px": png_extent(&ue_png)?,
            "log_markers": expected,
            "last_echoed_cvars": later,
            "gpu_scope_occurrences": trace_scopes(&trace)?,
        },
        "mismatches_or_missing_evidence": diffs,
        "source_sha256": source_sha256,
    });

    if scene == "sponza" {
        let assembly = root.join(ue).join("Input/contract.json");
        let imported = root.join(ue).join("Logs/import.json");
        let courtyard_hdr = root.join(ue).join("Input/Courtyard.hdr");
        let assembly_data = read_json_strict(&assembly)?;
        let import_data = read_json_strict(&imported)?;
        let meshes = import_data["meshes"].as_object().ok_or("missing meshes")?;
        let triangles: u64 = meshes
            .values()
            .map(|p| p["triangles_if_render_data_available"].as_u64().unwrap_or(0))
            .sum();
        let textures_len = import_data["textures"]
            .as_array()
            .map_or(0, Vec::len)
            .max(import_data["textures"].as_object().map_or(0, Map::len));
        let mat_count = import_data["material_count"].as_u64().unwrap_or(0);
        require(
            meshes.len() == 103
                && selected["model"]["primitives"].as_u64() == Some(103)
                && triangles == 262267
                && selected["model"]["triangles"].as_u64() == Some(262267)
                && textures_len == 69
                && assembly_data["source_images"].as_u64() == Some(69)
                && mat_count == 25
                && selected["model"]["materials"].as_u64() == Some(25),
            "Sponza import geometry/material contract drift",
        )?;
        require(
            receipt["asset_manifest_sha256"] == assembly_data["source_manifest_sha256"]
                && receipt["scene_sha256"] == assembly_data["source_scene_sha256"]
                && json_eq_numeric(&receipt["camera_traversal"], &assembly_data["traversal"]),
            "Sponza source hash or key-pose mismatch",
        )?;
        report["shared_scene_inputs"] = json!({
            "primitives": meshes.len(),
            "triangles": triangles,
            "materials": mat_count,
            "images": 69,
            "camera_key_poses": receipt["camera_traversal"].as_array().map_or(0, Vec::len),
            "manifest_sha256": receipt["asset_manifest_sha256"],
            "scene_sha256": receipt["scene_sha256"],
        });
        let sha_map = report["source_sha256"].as_object_mut().unwrap();
        for p in [&assembly, &imported, &courtyard_hdr] {
            sha_map.insert(rel_posix(root, p), json!(sha256_file(p)?));
        }
    }
    Ok(report)
}

pub fn run_audit_retained(evidence_root: &Path) -> Result<Value, String> {
    let root = fs::canonicalize(evidence_root).map_err(|e| format!("{}: {e}", evidence_root.display()))?;
    let studio = audit_capture(&root, "studio")?;
    let sponza = audit_capture(&root, "sponza")?;
    Ok(json!({ "studio": studio, "sponza": sponza }))
}

// ---------------------------------------------------------------------------
// 3. Subcommand: compare (exact port of scripts/bench-photoreal-reference/compare.py)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ImageRgb {
    width: usize,
    height: usize,
    rgb: Vec<[f32; 3]>,
}

#[derive(Clone)]
struct Mask2D {
    width: usize,
    height: usize,
    bits: Vec<bool>,
}

/// Pure-Rust IEEE-754 binary16 (little-endian half-float) to f32 decoder.
fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits as u32) & 0x8000) << 16;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let frac = (bits & 0x03FF) as u32;
    let f32_bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let mut m = frac;
            let mut e = 127i32 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | ((e as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (frac << 13)
    } else {
        sign | ((exp + 112) << 23) | (frac << 13)
    };
    f32::from_bits(f32_bits)
}

fn read_mask_png(path: &Path) -> Result<Mask2D, String> {
    let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoder = png::Decoder::new(Cursor::new(&raw));
    let mut reader = decoder
        .read_info()
        .map_err(|_| "The mask must be a single-channel 8-bit PNG".to_string())?;
    let info = reader.info();
    require(
        info.color_type == png::ColorType::Grayscale && info.bit_depth == png::BitDepth::Eight,
        "The mask must be a single-channel 8-bit PNG",
    )?;
    let (w, h) = (info.width as usize, info.height as usize);
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let data = &buf[..frame.buffer_size()];
    let mut any = false;
    let mut bits = Vec::with_capacity(w * h);
    for &v in data {
        require(
            v == 0 || v == 255,
            "The mask must contain selected pixels and only values 0 and 255",
        )?;
        if v == 255 {
            any = true;
            bits.push(true);
        } else {
            bits.push(false);
        }
    }
    require(any, "The mask must contain selected pixels and only values 0 and 255")?;
    Ok(Mask2D { width: w, height: h, bits })
}

fn check_opacity_u8(alpha: &[u8], w: usize, h: usize, mask: Option<&Mask2D>, path: &Path) -> Result<(), String> {
    if let Some(m) = mask {
        require(m.width == w && m.height == h, "Mask and capture dimensions differ")?;
        for (&a, &sel) in alpha.iter().zip(&m.bits) {
            if sel && a != 255 {
                return Err(format!("{} contains uncomposited pixels in the evaluated region", path.display()));
            }
        }
    } else if alpha.iter().any(|&a| a != 255) {
        return Err(format!("{} contains uncomposited pixels in the evaluated region", path.display()));
    }
    Ok(())
}

fn check_opacity_f32(alpha: &[f32], w: usize, h: usize, mask: Option<&Mask2D>, path: &Path) -> Result<(), String> {
    if let Some(m) = mask {
        require(m.width == w && m.height == h, "Mask and capture dimensions differ")?;
        for (&a, &sel) in alpha.iter().zip(&m.bits) {
            if sel && a != 1.0 {
                return Err(format!("{} contains uncomposited pixels in the evaluated region", path.display()));
            }
        }
    }
    Ok(())
}

fn inspect_png_chunks(bytes: &[u8], path: &Path) -> Result<(), String> {
    require(
        bytes.len() >= 25 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
        format!("{} must be an RGB or opaque RGBA PNG", path.display()),
    )?;
    require(
        bytes[24] == 8,
        format!("{} must contain 8-bit channels", path.display()),
    )?;
    let mut pos = 8usize;
    let mut has_srgb = false;
    let mut has_iccp = false;
    let mut gamma: Option<f64> = None;
    let mut chrm: Option<[f64; 8]> = None;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_end = pos + 8 + len;
        if data_end > bytes.len() {
            break;
        }
        let data = &bytes[pos + 8..data_end];
        match kind {
            b"sRGB" => has_srgb = true,
            b"iCCP" => has_iccp = true,
            b"gAMA" if data.len() == 4 => {
                gamma = Some(u32::from_be_bytes(data.try_into().unwrap()) as f64 / 100_000.0);
            }
            b"cHRM" if data.len() == 32 => {
                let mut vals = [0.0f64; 8];
                for k in 0..8 {
                    vals[k] = u32::from_be_bytes(data[k * 4..k * 4 + 4].try_into().unwrap()) as f64 / 100_000.0;
                }
                chrm = Some(vals);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = data_end + 4;
    }
    if has_iccp {
        return Err(format!(
            "{} embeds an ICC profile; ICC color-profile conversion requires scripts/bench-photoreal-reference/compare.py",
            path.display()
        ));
    }
    if !has_srgb {
        if let Some(g) = gamma {
            require(
                (g - 0.45455).abs() <= 0.001,
                format!("{} declares a different transfer function", path.display()),
            )?;
        }
        if let Some(p) = chrm {
            let srgb_chrm = [0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06];
            let close = p
                .iter()
                .zip(srgb_chrm)
                .all(|(a, b)| (a - b).abs() <= 0.001 + 1e-5 * b.abs());
            require(
                close,
                format!("{} needs an ICC profile for conversion to sRGB", path.display()),
            )?;
        }
    }
    Ok(())
}

fn read_compare_png(path: &Path, mask: Option<&Mask2D>) -> Result<ImageRgb, String> {
    let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    inspect_png_chunks(&raw, path)?;
    let decoder = png::Decoder::new(Cursor::new(&raw));
    let mut reader = decoder
        .read_info()
        .map_err(|_| format!("{} must be an RGB or opaque RGBA PNG", path.display()))?;
    let info = reader.info();
    require(
        matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba)
            && info.bit_depth == png::BitDepth::Eight,
        format!("{} must be an RGB or opaque RGBA PNG", path.display()),
    )?;
    let (w, h) = (info.width as usize, info.height as usize);
    let color_type = info.color_type;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let data = &buf[..frame.buffer_size()];

    let mut rgb = Vec::with_capacity(w * h);
    match color_type {
        png::ColorType::Rgb => {
            for px in data.as_chunks::<3>().0 {
                rgb.push([px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0]);
            }
        }
        png::ColorType::Rgba => {
            let mut alpha = Vec::with_capacity(w * h);
            for px in data.as_chunks::<4>().0 {
                alpha.push(px[3]);
                rgb.push([px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0]);
            }
            check_opacity_u8(&alpha, w, h, mask, path)?;
        }
        _ => unreachable!(),
    }
    Ok(ImageRgb { width: w, height: h, rgb })
}

fn read_compare_hdr(path: &Path, extent: Option<[usize; 2]>, mask: Option<&Mask2D>) -> Result<ImageRgb, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext == "exr" {
        return Err(
            "OpenEXR (.exr) comparison is not bundled in pure-Rust aether-bench without adding an EXR crate; use scripts/bench-photoreal-reference/compare.py for .exr files or export tightly-packed .rgba16f"
                .into(),
        );
    }
    if ext != "rgba16f" {
        return Err("Scene-linear inputs must be EXR or tightly packed RGBA16F".into());
    }
    let Some([w, h]) = extent.filter(|[w, h]| *w > 0 && *h > 0) else {
        return Err("Tightly packed RGBA16F captures require --hdr-extent WIDTH HEIGHT".into());
    };
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    require(
        data.len() == w * h * 8,
        format!("Unexpected byte count for {}", path.display()),
    )?;
    let mut rgb = Vec::with_capacity(w * h);
    let mut alpha = Vec::with_capacity(w * h);
    for chunk in data.as_chunks::<8>().0 {
        let r = f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]]));
        let g = f16_to_f32(u16::from_le_bytes([chunk[2], chunk[3]]));
        let b = f16_to_f32(u16::from_le_bytes([chunk[4], chunk[5]]));
        let a = f16_to_f32(u16::from_le_bytes([chunk[6], chunk[7]]));
        require(
            r.is_finite() && g.is_finite() && b.is_finite(),
            format!("{} contains invalid scene-linear RGB samples", path.display()),
        )?;
        rgb.push([r, g, b]);
        alpha.push(a);
    }
    check_opacity_f32(&alpha, w, h, mask, path)?;
    Ok(ImageRgb { width: w, height: h, rgb })
}

fn srgb_to_linear_f64(c: f32) -> f64 {
    let v = c as f64;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn quantile_linear(mut vals: Vec<f64>, q: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(f64::total_cmp);
    let pos = q * (vals.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    vals[lo] + frac * (vals[hi] - vals[lo])
}

/// Exact 11-tap Gaussian (`sigma=1.5`, `truncate=3.5`) separable 2D filter with `reflect` border mode,
/// matching `scipy.ndimage.gaussian_filter` used inside `skimage.metrics.structural_similarity`.
fn gaussian_11_separable(src: &[f64], w: usize, h: usize) -> Vec<f64> {
    let mut k = [0.0f64; 11];
    let mut sum = 0.0;
    for (i, slot) in k.iter_mut().enumerate() {
        let d = i as f64 - 5.0;
        let v = (-0.5 * (d * d) / (1.5 * 1.5)).exp();
        *slot = v;
        sum += v;
    }
    for v in &mut k {
        *v /= sum;
    }

    let reflect = |idx: isize, len: isize| -> usize {
        let mut p = idx;
        loop {
            if p < 0 {
                p = -p - 1;
            } else if p >= len {
                p = 2 * len - p - 1;
            } else {
                return p as usize;
            }
        }
    };

    let mut tmp = vec![0.0f64; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0;
            if x >= 5 && x + 5 < w {
                for t in 0..11 {
                    acc += src[row + x + t - 5] * k[t];
                }
            } else {
                for (t, &kv) in k.iter().enumerate() {
                    let sx = reflect(x as isize + t as isize - 5, w as isize);
                    acc += src[row + sx] * kv;
                }
            }
            tmp[row + x] = acc;
        }
    }
    let mut dst = vec![0.0f64; w * h];
    for y in 0..h {
        if y >= 5 && y + 5 < h {
            for x in 0..w {
                let mut acc = 0.0;
                for (t, &kv) in k.iter().enumerate() {
                    acc += tmp[(y + t - 5) * w + x] * kv;
                }
                dst[y * w + x] = acc;
            }
        } else {
            for x in 0..w {
                let mut acc = 0.0;
                for (t, &kv) in k.iter().enumerate() {
                    let sy = reflect(y as isize + t as isize - 5, h as isize);
                    acc += tmp[sy * w + x] * kv;
                }
                dst[y * w + x] = acc;
            }
        }
    }
    dst
}

fn score_sdr(reference: &ImageRgb, candidate: &ImageRgb, mask: Option<&Mask2D>) -> Result<Value, String> {
    require(
        reference.width == candidate.width && reference.height == candidate.height,
        "Capture dimensions differ",
    )?;
    let (w, h) = (reference.width, reference.height);
    require(
        w >= 11 && h >= 11,
        "The SSIM window requires at least 11 pixels on each side",
    )?;

    let mut lx = Vec::with_capacity(w * h);
    let mut ly = Vec::with_capacity(w * h);
    for (r, c) in reference.rgb.iter().zip(&candidate.rgb) {
        let l1 = (0.2126f32 * r[0] + 0.7152f32 * r[1] + 0.0722f32 * r[2]) as f64;
        let l2 = (0.2126f32 * c[0] + 0.7152f32 * c[1] + 0.0722f32 * c[2]) as f64;
        lx.push(l1);
        ly.push(l2);
    }

    let ux = gaussian_11_separable(&lx, w, h);
    let uy = gaussian_11_separable(&ly, w, h);
    let lx2: Vec<f64> = lx.iter().map(|v| v * v).collect();
    let ly2: Vec<f64> = ly.iter().map(|v| v * v).collect();
    let lxy: Vec<f64> = lx.iter().zip(&ly).map(|(a, b)| a * b).collect();
    let uxx = gaussian_11_separable(&lx2, w, h);
    let uyy = gaussian_11_separable(&ly2, w, h);
    let uxy = gaussian_11_separable(&lxy, w, h);

    let c1 = 0.01f64 * 0.01f64;
    let c2 = 0.03f64 * 0.03f64;

    let mut ssim_sum = 0.0f64;
    let mut center_count = 0usize;

    if let Some(m) = mask {
        let mut h_ok = vec![false; w * h];
        for y in 0..h {
            let mut run = 0usize;
            for x in 0..w {
                if m.bits[y * w + x] {
                    run += 1;
                } else {
                    run = 0;
                }
                if x >= 10 && run >= 11 {
                    h_ok[y * w + (x - 5)] = true;
                }
            }
        }
        for x in 5..w - 5 {
            let mut run = 0usize;
            for y in 0..h {
                if h_ok[y * w + x] {
                    run += 1;
                } else {
                    run = 0;
                }
                if y >= 10 && run >= 11 {
                    let cy = y - 5;
                    let idx = cy * w + x;
                    let vx = uxx[idx] - ux[idx] * ux[idx];
                    let vy = uyy[idx] - uy[idx] * uy[idx];
                    let vxy = uxy[idx] - ux[idx] * uy[idx];
                    let num = (2.0 * ux[idx] * uy[idx] + c1) * (2.0 * vxy + c2);
                    let den = (ux[idx] * ux[idx] + uy[idx] * uy[idx] + c1) * (vx + vy + c2);
                    ssim_sum += num / den;
                    center_count += 1;
                }
            }
        }
        require(
            center_count > 0,
            "The mask must contain a complete 11 by 11 SSIM window",
        )?;
    } else {
        for y in 5..h - 5 {
            for x in 5..w - 5 {
                let idx = y * w + x;
                let vx = uxx[idx] - ux[idx] * ux[idx];
                let vy = uyy[idx] - uy[idx] * uy[idx];
                let vxy = uxy[idx] - ux[idx] * uy[idx];
                let num = (2.0 * ux[idx] * uy[idx] + c1) * (2.0 * vxy + c2);
                let den = (ux[idx] * ux[idx] + uy[idx] * uy[idx] + c1) * (vx + vy + c2);
                ssim_sum += num / den;
                center_count += 1;
            }
        }
    }

    let mut abs_diffs = Vec::new();
    let mut sq_sum = 0.0f64;
    let mut abs_sum = 0.0f64;
    let mut eval_px = 0usize;
    let mut identical = true;

    for i in 0..w * h {
        if mask.is_some_and(|m| !m.bits[i]) {
            continue;
        }
        eval_px += 1;
        for ch in 0..3 {
            let d = srgb_to_linear_f64(reference.rgb[i][ch]) - srgb_to_linear_f64(candidate.rgb[i][ch]);
            if d != 0.0 {
                identical = false;
            }
            let ad = d.abs();
            sq_sum += d * d;
            abs_sum += ad;
            abs_diffs.push(ad);
        }
    }

    let channels = (eval_px * 3) as f64;
    let rmse = (sq_sum / channels).sqrt();
    let mae = abs_sum / channels;
    let p99 = quantile_linear(abs_diffs, 0.99);
    let psnr = if rmse > 0.0 {
        json!(-20.0 * rmse.log10())
    } else {
        Value::Null
    };

    Ok(json!({
        "evaluated_pixels": eval_px,
        "ssim_centers": center_count,
        "display_luma_ssim": ssim_sum / center_count as f64,
        "linear_display_rgb_rmse": rmse,
        "linear_display_rgb_mae": mae,
        "linear_display_rgb_p99_absolute_error": p99,
        "linear_display_rgb_psnr_db": psnr,
        "identical_pixels": identical,
    }))
}

fn score_hdr(reference: &ImageRgb, candidate: &ImageRgb, mask: Option<&Mask2D>) -> Result<Value, String> {
    require(
        reference.width == candidate.width && reference.height == candidate.height,
        "Capture dimensions differ",
    )?;
    let n = reference.width * reference.height;
    let mut abs_diffs = Vec::new();
    let mut sq_sum = 0.0f64;
    let mut abs_sum = 0.0f64;
    let mut log_luma_abs = 0.0f64;
    let mut ref_above_one = 0usize;
    let mut cand_above_one = 0usize;
    let mut eval_px = 0usize;
    let mut identical = true;

    for i in 0..n {
        if mask.is_some_and(|m| !m.bits[i]) {
            continue;
        }
        eval_px += 1;
        let r = reference.rgb[i];
        let c = candidate.rgb[i];
        if r[0].max(r[1]).max(r[2]) > 1.0 {
            ref_above_one += 1;
        }
        if c[0].max(c[1]).max(c[2]) > 1.0 {
            cand_above_one += 1;
        }
        let lr = (0.2126 * r[0] as f64 + 0.7152 * r[1] as f64 + 0.0722 * r[2] as f64).max(0.0);
        let lc = (0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64).max(0.0);
        log_luma_abs += ((1.0 + lr).log2() - (1.0 + lc).log2()).abs();
        for ch in 0..3 {
            if r[ch] != c[ch] {
                identical = false;
            }
            let d = r[ch] as f64 - c[ch] as f64;
            let ad = d.abs();
            sq_sum += d * d;
            abs_sum += ad;
            abs_diffs.push(ad);
        }
    }
    require(eval_px > 0, "The region contains no selected pixels")?;
    let channels = (eval_px * 3) as f64;
    Ok(json!({
        "evaluated_pixels": eval_px,
        "linear_scene_rgb_rmse": (sq_sum / channels).sqrt(),
        "linear_scene_rgb_mae": abs_sum / channels,
        "linear_scene_rgb_p99_absolute_error": quantile_linear(abs_diffs, 0.99),
        "log2_one_plus_luminance_mae": log_luma_abs / eval_px as f64,
        "reference_pixels_above_one": ref_above_one,
        "candidate_pixels_above_one": cand_above_one,
        "identical_pixels": identical,
    }))
}

fn crop_image(img: &ImageRgb, x: usize, y: usize, w: usize, h: usize) -> ImageRgb {
    let mut rgb = Vec::with_capacity(w * h);
    for row in y..y + h {
        let start = row * img.width + x;
        rgb.extend_from_slice(&img.rgb[start..start + w]);
    }
    ImageRgb { width: w, height: h, rgb }
}

fn crop_mask(mask: &Mask2D, x: usize, y: usize, w: usize, h: usize) -> Mask2D {
    let mut bits = Vec::with_capacity(w * h);
    for row in y..y + h {
        let start = row * mask.width + x;
        bits.extend_from_slice(&mask.bits[start..start + w]);
    }
    Mask2D { width: w, height: h, bits }
}

fn cmd_compare(args: &[String]) -> Result<Value, String> {
    let mut pos = Vec::new();
    let mut crop: Option<[usize; 4]> = None;
    let mut mask_path: Option<PathBuf> = None;
    let mut linear_rec709 = false;
    let mut hdr_extent: Option<[usize; 2]> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--linear-rec709" => {
                linear_rec709 = true;
                i += 1;
            }
            "--mask" => {
                let p = args.get(i + 1).ok_or("--mask requires a path")?;
                mask_path = Some(PathBuf::from(p));
                i += 2;
            }
            "--crop" => {
                if i + 4 >= args.len() {
                    return Err("--crop requires X Y WIDTH HEIGHT".into());
                }
                let vals: Vec<usize> = args[i + 1..=i + 4]
                    .iter()
                    .map(|s| s.parse::<usize>().map_err(|_| "invalid --crop integer".to_string()))
                    .collect::<Result<_, _>>()?;
                crop = Some([vals[0], vals[1], vals[2], vals[3]]);
                i += 5;
            }
            "--hdr-extent" => {
                if i + 2 >= args.len() {
                    return Err("--hdr-extent requires WIDTH HEIGHT".into());
                }
                let w = args[i + 1].parse::<usize>().map_err(|_| "invalid width")?;
                let h = args[i + 2].parse::<usize>().map_err(|_| "invalid height")?;
                hdr_extent = Some([w, h]);
                i += 3;
            }
            other if other.starts_with("--") => return Err(format!("unknown compare flag '{other}'")),
            other => {
                pos.push(PathBuf::from(other));
                i += 1;
            }
        }
    }
    require(
        pos.len() == 2,
        "usage: aether-bench compare <reference> <candidate> [--crop X Y W H] [--mask MASK.png] [--linear-rec709] [--hdr-extent W H]",
    )?;
    if hdr_extent.is_some() && !linear_rec709 {
        return Err("--hdr-extent requires --linear-rec709".into());
    }
    let mask = match &mask_path {
        Some(p) => Some(read_mask_png(p)?),
        None => None,
    };
    let (reference, candidate) = if linear_rec709 {
        (
            read_compare_hdr(&pos[0], hdr_extent, mask.as_ref())?,
            read_compare_hdr(&pos[1], hdr_extent, mask.as_ref())?,
        )
    } else {
        (
            read_compare_png(&pos[0], mask.as_ref())?,
            read_compare_png(&pos[1], mask.as_ref())?,
        )
    };
    require(
        reference.width == candidate.width && reference.height == candidate.height,
        "Capture dimensions differ",
    )?;
    let (w, h) = (reference.width, reference.height);
    if let Some(m) = &mask {
        require(m.width == w && m.height == h, "Mask and capture dimensions differ")?;
    }
    let [x, y, cw, ch] = crop.unwrap_or([0, 0, w, h]);
    let min_dim = if linear_rec709 { 1 } else { 11 };
    require(
        cw >= min_dim && ch >= min_dim && x + cw <= w && y + ch <= h,
        "The crop must fit both captures and the selected metric window",
    )?;
    let ref_crop = crop_image(&reference, x, y, cw, ch);
    let cand_crop = crop_image(&candidate, x, y, cw, ch);
    let mask_crop = mask.as_ref().map(|m| crop_mask(m, x, y, cw, ch));

    let mut result = if linear_rec709 {
        score_hdr(&ref_crop, &cand_crop, mask_crop.as_ref())?
    } else {
        score_sdr(&ref_crop, &cand_crop, mask_crop.as_ref())?
    };
    result["dimensions"] = json!([w, h]);
    result["crop_xywh"] = json!([x, y, cw, ch]);
    result["reference"] = json!({
        "file": pos[0].file_name().and_then(|s| s.to_str()).unwrap_or(""),
        "sha256": sha256_file(&pos[0])?,
    });
    result["candidate"] = json!({
        "file": pos[1].file_name().and_then(|s| s.to_str()).unwrap_or(""),
        "sha256": sha256_file(&pos[1])?,
    });
    if let Some(mp) = &mask_path {
        result["mask"] = json!({
            "file": mp.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            "sha256": sha256_file(mp)?,
        });
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// 4. Subcommand: fg-quality (exact port of scripts/measure-fsr-framegen-quality.py)
// ---------------------------------------------------------------------------

const FG_METHODS: [&str; 3] = ["fsr", "previous_endpoint", "linear_blend"];
const FG_REGIONS: [&str; 4] = [
    "all",
    "moving_foreground",
    "static_visible_background",
    "disoccluded_background",
];

fn read_fg_frame(path: &Path, width: usize, height: usize) -> Result<(Vec<[f32; 3]>, String), String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    require(
        data.len() == width * height * 8,
        format!("Unexpected RGBA16F size in {}", path.display()),
    )?;
    let hash = sha256_bytes(&data);
    let mut rgb = Vec::with_capacity(width * height);
    for chunk in data.as_chunks::<8>().0 {
        let r = f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]]));
        let g = f16_to_f32(u16::from_le_bytes([chunk[2], chunk[3]]));
        let b = f16_to_f32(u16::from_le_bytes([chunk[4], chunk[5]]));
        let a = f16_to_f32(u16::from_le_bytes([chunk[6], chunk[7]]));
        require(
            r.is_finite() && g.is_finite() && b.is_finite() && a.is_finite(),
            format!("Nonfinite data in {}", path.display()),
        )?;
        rgb.push([r, g, b]);
    }
    Ok((rgb, hash))
}

fn fg_summarize(squared: f64, absolute: f64, pixels: usize) -> Value {
    let channels = (pixels * 3) as f64;
    json!({
        "pixels": pixels,
        "linear_rgb_rmse": (squared / channels).sqrt(),
        "linear_rgb_mae": absolute / channels,
    })
}

pub fn run_fg_quality(capture_dir: &Path, report_path: &Path) -> Result<Value, String> {
    let capture: Value = serde_json::from_str(
        &fs::read_to_string(capture_dir.join("capture.json"))
            .map_err(|e| format!("read capture.json: {e}"))?,
    )
    .map_err(|e| format!("parse capture.json: {e}"))?;

    let width = capture["render_extent"][0].as_u64().ok_or("missing render_extent[0]")? as usize;
    let height = capture["render_extent"][1].as_u64().ok_or("missing render_extent[1]")? as usize;
    require(
        capture["generated_extent"] == json!([width, height])
            && capture["jitter_px"][0].as_f64() == Some(0.0)
            && capture["jitter_px"][1].as_f64() == Some(0.0),
        "Expected matching extents and zero raster jitter",
    )?;

    let fixture = &capture["fixture"];
    let fg_depth = fixture["camera_z"].as_f64().unwrap() - fixture["foreground_z"].as_f64().unwrap();
    let bg_depth = fixture["camera_z"].as_f64().unwrap() - fixture["background_z"].as_f64().unwrap();
    let hx = fixture["foreground_half_extents"][0].as_f64().unwrap();
    let hy = fixture["foreground_half_extents"][1].as_f64().unwrap();
    let fov_rad = fixture["vertical_fov_deg"].as_f64().unwrap().to_radians();
    let focal = height as f64 / (2.0 * (fov_rad * 0.5).tan());

    let mut totals = [[[0.0f64; 3]; 3]; 4];
    let mut pair_reports = Vec::new();
    let pairs = capture["pairs"].as_array().ok_or("missing pairs array")?;

    let read_xy = |v: &Value| -> [f64; 2] { [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()] };

    for pair in pairs {
        let tick = pair["end_tick"].as_u64().ok_or("missing end_tick")?;
        let folder = capture_dir.join(format!("pair-{tick:02}"));
        let (prev_rgb, prev_sha) = read_fg_frame(&folder.join("previous.rgba16f"), width, height)?;
        let (curr_rgb, curr_sha) = read_fg_frame(&folder.join("current.rgba16f"), width, height)?;
        let (gen_rgb, gen_sha) = read_fg_frame(&folder.join("generated.rgba16f"), width, height)?;
        let (mid_rgb, mid_sha) = read_fg_frame(&folder.join("midpoint.rgba16f"), width, height)?;
        require(
            gen_sha != prev_sha && gen_sha != curr_sha,
            format!("Generated frame repeats an endpoint at tick {tick}"),
        )?;

        let mid_cam = read_xy(&pair["midpoint"]["camera_xy"]);
        let mid_fg = read_xy(&pair["midpoint"]["foreground_xy"]);
        let prev_cam = read_xy(&pair["previous"]["camera_xy"]);
        let prev_fg = read_xy(&pair["previous"]["foreground_xy"]);
        let curr_cam = read_xy(&pair["current"]["camera_xy"]);
        let curr_fg = read_xy(&pair["current"]["foreground_xy"]);

        let mut pair_acc = [[[0.0f64; 2]; 3]; 4];
        let mut region_counts = [0usize; 4];
        let mut inter = 0usize;
        let mut uni = 0usize;

        for y in 0..height {
            let ry = (height as f64 * 0.5 - y as f64 - 0.5) / focal;
            for x in 0..width {
                let rx = (x as f64 + 0.5 - width as f64 * 0.5) / focal;
                let idx = y * width + x;

                let fg_proj_x = mid_cam[0] + rx * fg_depth;
                let fg_proj_y = mid_cam[1] + ry * fg_depth;
                let is_fg = (fg_proj_x - mid_fg[0]).abs() < hx && (fg_proj_y - mid_fg[1]).abs() < hy;

                let bg_x = mid_cam[0] + rx * bg_depth;
                let bg_y = mid_cam[1] + ry * bg_depth;

                let endpoint_vis = |cam: [f64; 2], fg: [f64; 2]| -> (bool, bool) {
                    let rel_x = bg_x - cam[0];
                    let rel_y = bg_y - cam[1];
                    let occ_x = cam[0] + rel_x * fg_depth / bg_depth;
                    let occ_y = cam[1] + rel_y * fg_depth / bg_depth;
                    let occ = (occ_x - fg[0]).abs() < hx && (occ_y - fg[1]).abs() < hy;
                    let sx = rel_x * focal / bg_depth;
                    let sy = rel_y * focal / bg_depth;
                    let in_view = sx.abs() < width as f64 * 0.5 && sy.abs() < height as f64 * 0.5;
                    (occ, in_view)
                };

                let (prior_occ, prior_in) = endpoint_vis(prev_cam, prev_fg);
                let (curr_occ, curr_in) = endpoint_vis(curr_cam, curr_fg);

                let rendered_fg = mid_rgb[idx][0] > 1.6 * mid_rgb[idx][1];
                if is_fg && rendered_fg {
                    inter += 1;
                }
                if is_fg || rendered_fg {
                    uni += 1;
                }

                let is_static_bg = !is_fg && !prior_occ && !curr_occ && prior_in && curr_in;
                let is_disocc = !is_fg && prior_occ && prior_in;
                require(
                    !(is_fg && is_disocc) && !(is_static_bg && is_disocc),
                    "Projected masks overlap",
                )?;

                let m = mid_rgb[idx];
                let p = prev_rgb[idx];
                let c = curr_rgb[idx];
                let g = gen_rgb[idx];
                let blend = [0.5 * (p[0] + c[0]), 0.5 * (p[1] + c[1]), 0.5 * (p[2] + c[2])];
                let errs = [
                    [g[0] - m[0], g[1] - m[1], g[2] - m[2]],
                    [p[0] - m[0], p[1] - m[1], p[2] - m[2]],
                    [blend[0] - m[0], blend[1] - m[1], blend[2] - m[2]],
                ];

                let active = [true, is_fg, is_static_bg, is_disocc];
                for r_idx in 0..4 {
                    if !active[r_idx] {
                        continue;
                    }
                    region_counts[r_idx] += 1;
                    for m_idx in 0..3 {
                        let e = errs[m_idx];
                        let sq = (e[0] as f64).powi(2) + (e[1] as f64).powi(2) + (e[2] as f64).powi(2);
                        let ab = (e[0] as f64).abs() + (e[1] as f64).abs() + (e[2] as f64).abs();
                        pair_acc[r_idx][m_idx][0] += sq;
                        pair_acc[r_idx][m_idx][1] += ab;
                    }
                }
            }
        }

        let iou = inter as f64 / uni.max(1) as f64;
        require(
            iou >= 0.995,
            format!("Foreground projection disagrees with rendered midpoint at {tick}: IoU={iou:.6}"),
        )?;

        let mut metrics = Map::new();
        for (r_idx, r_name) in FG_REGIONS.iter().enumerate() {
            let px = region_counts[r_idx];
            require(px > 0, format!("Empty {r_name} mask at tick {tick}"))?;
            let mut r_obj = Map::new();
            for (m_idx, m_name) in FG_METHODS.iter().enumerate() {
                let sq = pair_acc[r_idx][m_idx][0];
                let ab = pair_acc[r_idx][m_idx][1];
                totals[r_idx][m_idx][0] += sq;
                totals[r_idx][m_idx][1] += ab;
                totals[r_idx][m_idx][2] += px as f64;
                r_obj.insert((*m_name).into(), fg_summarize(sq, ab, px));
            }
            metrics.insert((*r_name).into(), Value::Object(r_obj));
        }

        pair_reports.push(json!({
            "end_tick": tick,
            "rendered_foreground_iou": iou,
            "sha256": {
                "previous": prev_sha,
                "current": curr_sha,
                "generated": gen_sha,
                "midpoint": mid_sha,
            },
            "metrics": Value::Object(metrics),
        }));
    }

    let mut agg_map = Map::new();
    for (r_idx, r_name) in FG_REGIONS.iter().enumerate() {
        let mut r_obj = Map::new();
        for (m_idx, m_name) in FG_METHODS.iter().enumerate() {
            r_obj.insert(
                (*m_name).into(),
                fg_summarize(
                    totals[r_idx][m_idx][0],
                    totals[r_idx][m_idx][1],
                    totals[r_idx][m_idx][2] as usize,
                ),
            );
        }
        agg_map.insert((*r_name).into(), Value::Object(r_obj));
    }
    let aggregate = Value::Object(agg_map);
    let report = json!({
        "capture": capture,
        "scope": "scene-linear RGB, native dimensions, 0.5-tick ground truth",
        "baselines": {
            "previous_endpoint": "choose previous on midpoint tie",
            "linear_blend": "0.5 per endpoint"
        },
        "regions": {
            "all": "every pixel",
            "moving_foreground": "moving rectangle visible at reference midpoint",
            "static_visible_background": "midpoint background point in both endpoint frusta and unoccluded in both",
            "disoccluded_background": "midpoint background point in previous frustum but covered by previous rectangle"
        },
        "aggregate": aggregate,
        "pairs": pair_reports,
    });
    if let Some(parent) = report_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    fs::write(
        report_path,
        format!("{}\n", serde_json::to_string_pretty(&report).unwrap()),
    )
    .map_err(|e| format!("write {}: {e}", report_path.display()))?;
    Ok(aggregate)
}

fn run_pipeline_subsystems() -> Result<Value, String> {
    use aether_core::asset_meta::{AiProvenance, AssetId};
    use aether_core::audio::{synth_sfx, AudioEngine, AudioSource, SfxPreset};
    use aether_core::audio_device::{AudioDeviceConfig, AudioOutputDevice};
    use aether_core::nav::{lane_bake, BakeObstacle, LaneBakeOpts, NavMesh, NavPoint};
    use aether_core::physics_ext::TriMeshCollider;
    use aether_host::hot_reload::HotReloadManager;
    use aether_host::ws_viewport::{
        build_handshake_response, compute_websocket_accept, read_ws_frame,
        validate_upgrade_headers, write_ws_frame, MAX_CLIENT_WS_PAYLOAD, OPCODE_BINARY,
    };
    use aether_host::UnifiedBridge;
    use aether_render::asset_cook::{build_provenance_manifest, ProvenanceAssetRecord};
    use aether_render::{
        compress_rgba_to_bc7_mode6, cook_audio_bytes, cook_mesh_lods, generate_mip_chain_rgba8,
        ApakReader, ApakWriter, Renderer,
    };
    use glam::Vec3;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    // 1. Asset Cook + Provenance Manifest
    let t_cook = Instant::now();
    let mut pos = Vec::new();
    let mut nrm = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();
    let (lat, lon) = (10usize, 16usize);
    for iy in 0..=lat {
        let v = iy as f32 / lat as f32;
        let theta = v * std::f32::consts::PI;
        for ix in 0..=lon {
            let u = ix as f32 / lon as f32;
            let phi = u * std::f32::consts::TAU;
            let p = [theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin()];
            pos.push(p);
            nrm.push(p);
            uvs.push([u, v]);
        }
    }
    let stride = lon + 1;
    for iy in 0..lat {
        for ix in 0..lon {
            let i0 = (iy * stride + ix) as u32;
            let i1 = i0 + 1;
            let i2 = i0 + stride as u32;
            let i3 = i2 + 1;
            if iy > 0 {
                idx.extend_from_slice(&[i0, i2, i1]);
            }
            if iy + 1 < lat {
                idx.extend_from_slice(&[i1, i2, i3]);
            }
        }
    }
    let lods = cook_mesh_lods(&pos, &nrm, &uvs, &idx, &[1.0, 0.75, 0.5, 0.25]);
    let rgba = vec![180u8; 32 * 32 * 4];
    let mips = generate_mip_chain_rgba8(32, 32, &rgba, true);
    let mut writer = ApakWriter::new();
    for (i, (mw, mh, data)) in mips.iter().enumerate() {
        let bc7 = compress_rgba_to_bc7_mode6(*mw, *mh, data);
        writer.add_entry(&format!("textures/m{i}.bc7"), &bc7);
    }
    let samples = synth_sfx(SfxPreset::Chime, 48_000);
    let cooked_audio = cook_audio_bytes("chime", None, "wav", &samples, 48_000, 1)?;
    writer.add_audio_entry(&cooked_audio.entry_name, &cooked_audio.bytes);
    let prov = build_provenance_manifest(&[ProvenanceAssetRecord::from_asset_meta(
        AssetId::new_v4(),
        "meshes/sphere.glb",
        "mesh",
        Some(&AiProvenance {
            origin: "ai_assisted".to_string(),
            ai_generated: Some(true),
            provider: Some("forge3d_local".to_string()),
            human_authored_ratio: Some(0.65),
            disclose_steam: Some(true),
            ..Default::default()
        }),
    )?])?;
    writer.add_entry("provenance_manifest.json", prov.to_json_pretty()?.as_bytes());
    let apak = writer.finish();
    let reader = ApakReader::open(&apak)?;
    reader.verify_all()?;
    let cook_ms = t_cook.elapsed().as_secs_f64() * 1000.0;
    let cook_assets_per_sec = 3.0 / (cook_ms / 1000.0).max(1e-6);

    // 2. Audio + Live Hot-Reload
    let engine = Arc::new(Mutex::new(AudioEngine::new(48_000)));
    {
        let mut eng = engine.lock().unwrap();
        let mut src = AudioSource::new(1, [1.0, 0.0, -1.0], samples, 48_000);
        src.looping = true;
        eng.add_source(src);
    }
    let engine_cb = Arc::clone(&engine);
    let mut device = AudioOutputDevice::open_headless(
        AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: true,
        },
        move |out, sr, _ch| {
            if let Ok(mut eng) = engine_cb.lock() {
                eng.sample_rate = sr.max(8_000);
                eng.mix_stereo_into(out);
            }
        },
    );
    let t_mix = Instant::now();
    for _ in 0..50 {
        let _ = device.render_headless_frames(480);
    }
    let audio_mix_us = (t_mix.elapsed().as_secs_f64() * 1_000_000.0) / 50.0;
    device.stop();

    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let hr_dir = base
        .join("bench_scratch")
        .join(format!("aether_bench_hr_{}", std::process::id()));
    let _ = fs::remove_dir_all(&hr_dir);
    fs::create_dir_all(&hr_dir).map_err(|e| e.to_string())?;
    let wgsl_p = hr_dir.join("sub_tint.wgsl");
    fs::write(
        &wgsl_p,
        "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }\n",
    )
    .map_err(|e| e.to_string())?;
    let mut mgr = HotReloadManager::with_debounce(Duration::from_millis(20));
    mgr.watch(&hr_dir)?;
    let mut bridge = UnifiedBridge::new(Default::default());
    let mut renderer = Renderer::stub(64, 64);
    let mut imported_scene = None;
    let mut imported_audio = HashMap::new();
    let mut audio_eng = AudioEngine::new(48_000);
    std::thread::sleep(Duration::from_millis(35));
    mgr.poll_events(
        &mut bridge,
        &mut renderer,
        &mut imported_scene,
        &mut imported_audio,
        &mut audio_eng,
    );
    let before_reloads = mgr.shader_reload_count;
    let t_hr = Instant::now();
    fs::write(
        &wgsl_p,
        "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(0.2, 0.9, 0.4, 1.0); }\n",
    )
    .map_err(|e| e.to_string())?;
    while t_hr.elapsed() < Duration::from_millis(950) {
        mgr.poll_events(
            &mut bridge,
            &mut renderer,
            &mut imported_scene,
            &mut imported_audio,
            &mut audio_eng,
        );
        if mgr.shader_reload_count > before_reloads {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let hot_reload_ms = t_hr.elapsed().as_secs_f64() * 1000.0;
    let hr_ok = mgr.shader_reload_count > before_reloads && hot_reload_ms < 1000.0;
    let _ = fs::remove_dir_all(&hr_dir);

    // 3. WebSocket Viewport Loopback Latency
    let ws_frames = 30usize;
    let ws_payload = vec![0x5Au8; 8192];
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let srv_payload = ws_payload.clone();
    let srv = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_nodelay(true);
        let mut rdr = BufReader::new(stream.try_clone().unwrap());
        let mut req_line = String::new();
        let _ = rdr.read_line(&mut req_line);
        let mut hdrs = Vec::new();
        loop {
            let mut l = String::new();
            let _ = rdr.read_line(&mut l);
            let tr = l.trim_end_matches(&['\r', '\n'][..]);
            if tr.is_empty() {
                break;
            }
            if let Some((k, v)) = tr.split_once(':') {
                hdrs.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        let key = validate_upgrade_headers(&hdrs).unwrap();
        stream
            .write_all(build_handshake_response(&key).as_bytes())
            .unwrap();
        stream.flush().unwrap();
        for _ in 0..ws_frames {
            write_ws_frame(&mut stream, OPCODE_BINARY, &srv_payload).unwrap();
        }
    });
    let mut cli = TcpStream::connect(addr).map_err(|e| e.to_string())?;
    let _ = cli.set_nodelay(true);
    let _ = cli.set_read_timeout(Some(Duration::from_secs(5)));
    let ws_key = "dGhlIHNhbXBsZSBub25jZQ==";
    cli.write_all(
        format!(
            "GET /ws/viewport HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    cli.flush().map_err(|e| e.to_string())?;
    let mut cli_rdr = BufReader::new(cli);
    let mut status = String::new();
    cli_rdr.read_line(&mut status).map_err(|e| e.to_string())?;
    let expected_accept = compute_websocket_accept(ws_key);
    let mut got_accept = false;
    loop {
        let mut l = String::new();
        cli_rdr.read_line(&mut l).map_err(|e| e.to_string())?;
        let tr = l.trim_end_matches(&['\r', '\n'][..]);
        if tr.is_empty() {
            break;
        }
        if let Some((k, v)) = tr.split_once(':') {
            if k.trim().eq_ignore_ascii_case("sec-websocket-accept") && v.trim() == expected_accept
            {
                got_accept = true;
            }
        }
    }
    require(got_accept, "ws_viewport handshake missing Sec-WebSocket-Accept")?;
    let mut ws_lat = Vec::with_capacity(ws_frames);
    for _ in 0..ws_frames {
        let t0 = Instant::now();
        let f = read_ws_frame(&mut cli_rdr, MAX_CLIENT_WS_PAYLOAD)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unexpected ws EOF".to_string())?;
        require(f.payload.len() == ws_payload.len(), "ws payload size mismatch")?;
        ws_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let _ = srv.join();
    ws_lat.sort_by(|a, b| a.total_cmp(b));
    let ws_p50_ms = ws_lat[ws_lat.len() / 2];
    let ws_p95_ms = ws_lat[((ws_lat.len() as f64 * 0.95).ceil() as usize).min(ws_lat.len() - 1)];
    let ws_mean_ms = ws_lat.iter().sum::<f64>() / ws_lat.len() as f64;
    let ws_fps = 1000.0 / ws_mean_ms.max(1e-4);

    // 4. Nav & Collision Query Latency
    let t_nav = Instant::now();
    let opts = LaneBakeOpts {
        obstacles: vec![
            BakeObstacle { x: 0.0, z: 0.0, radius: 1.0 },
            BakeObstacle { x: 3.0, z: 2.0, radius: 0.8 },
        ],
        ..LaneBakeOpts::default()
    };
    let mut nav = NavMesh::new();
    let baked = lane_bake(&mut nav, &opts);
    let path = nav.path(NavPoint::new(-5.0, -5.0), NavPoint::new(5.0, 5.0));
    let nav_bake_ms = t_nav.elapsed().as_secs_f64() * 1000.0;

    let collider = TriMeshCollider::new(vec![
        [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0)],
        [Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, 5.0)],
    ]);
    let t_col = Instant::now();
    let mut col_hits = 0usize;
    for _ in 0..1000 {
        if collider
            .raycast(Vec3::new(0.0, 5.0, 0.0), Vec3::new(0.0, -1.0, 0.0), 20.0)
            .is_some()
        {
            col_hits += 1;
        }
    }
    let collision_query_us = (t_col.elapsed().as_secs_f64() * 1_000_000.0) / 1000.0;

    let pass = lods.len() == 4
        && reader.len() >= 4
        && hr_ok
        && audio_mix_us < 10_000.0
        && ws_p95_ms < 16.0
        && baked.polys > 0
        && path.is_some()
        && col_hits == 1000;

    Ok(json!({
        "pass": pass,
        "asset_cook": {
            "ms": cook_ms,
            "assets_per_sec": cook_assets_per_sec,
            "lod_levels": lods.len(),
            "apak_entries": reader.len(),
        },
        "audio_hot_reload": {
            "audio_mix_us": audio_mix_us,
            "hot_reload_ms": hot_reload_ms,
            "ok": hr_ok,
        },
        "ws_viewport": {
            "p50_ms": ws_p50_ms,
            "p95_ms": ws_p95_ms,
            "fps": ws_fps,
        },
        "nav_collision": {
            "nav_bake_ms": nav_bake_ms,
            "nav_polys": baked.polys,
            "collision_query_us": collision_query_us,
            "ray_hits": col_hits,
        }
    }))
}

fn run_phase4_bench() -> Result<Value, String> {
    use aether_core::world_doc::UnifiedScene;
    use aether_core::{
        build_greybox_mesh, export_greybox_glb, load_save_slot_verified, merge_greybox_meshes,
        register_greybox_in_parry, write_save_slot_atomic, DoorwayCut, GreyboxBrush, GreyboxShape,
        InputProfile, ParryPhysicsWorld, SaveGamePayload, WallSide,
    };
    use aether_host::ptex_import::parse_ptex_str;
    use aether_render::{pack_rgba_atlas, AtlasPackConfig, AtlasSpriteInput};
    use std::collections::BTreeMap;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    let brushes = [
        GreyboxBrush {
            id: "hall".to_string(),
            shape: GreyboxShape::RoomShell {
                width: 14.0,
                height: 4.5,
                depth: 12.0,
                wall_thickness: 0.35,
                doorways: vec![DoorwayCut {
                    wall: WallSide::South,
                    offset: 0.0,
                    width: 2.2,
                    height: 2.6,
                }],
            },
            position: [0.0, 0.0, 0.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.25,
            uv_scale: 0.5,
            material: "greybox_grid".to_string(),
        },
        GreyboxBrush {
            id: "stairs".to_string(),
            shape: GreyboxShape::Stairs {
                steps: 12,
                width: 2.8,
                height: 3.2,
                depth: 4.0,
            },
            position: [0.0, 0.0, -3.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.25,
            uv_scale: 0.5,
            material: "greybox_grid".to_string(),
        },
        GreyboxBrush {
            id: "arch".to_string(),
            shape: GreyboxShape::Arch {
                span: 3.0,
                height: 3.8,
                thickness: 0.45,
                depth: 0.6,
                segments: 14,
            },
            position: [0.0, 0.0, 6.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.25,
            uv_scale: 0.5,
            material: "greybox_grid".to_string(),
        },
    ];
    let t_gb = Instant::now();
    let meshes: Vec<_> = brushes
        .iter()
        .map(build_greybox_mesh)
        .collect::<Result<Vec<_>, _>>()?;
    let merged = merge_greybox_meshes(&meshes);
    let mesh_gen_ms = t_gb.elapsed().as_secs_f64() * 1000.0;

    let t_glb = Instant::now();
    let glb = export_greybox_glb("AetherPhase4", &merged)?;
    let glb_export_ms = t_glb.elapsed().as_secs_f64() * 1000.0;

    let mut parry_world = ParryPhysicsWorld::default();
    let parry_tris = register_greybox_in_parry(&mut parry_world, &merged)?;
    let t_ray = Instant::now();
    let mut hits = 0usize;
    for _ in 0..1000 {
        if parry_world.raycast([4.0, 1.5, 0.0], [0.0, 0.0, 1.0], 20.0)?.is_some() {
            hits += 1;
        }
    }
    let parry_ray_us = (t_ray.elapsed().as_secs_f64() * 1_000_000.0) / 1000.0;

    let sprites: Vec<AtlasSpriteInput> = (0..64u32)
        .map(|i| {
            let w = 24 + (i * 11) % 72;
            let h = 24 + (i * 19) % 72;
            AtlasSpriteInput {
                name: format!("hud_{i:02}"),
                width: w,
                height: h,
                rgba: vec![200u8; (w * h * 4) as usize],
            }
        })
        .collect();
    let t_atlas = Instant::now();
    let packed = pack_rgba_atlas(&sprites, AtlasPackConfig::default())?;
    let atlas_ms = t_atlas.elapsed().as_secs_f64() * 1000.0;
    let sprites_per_sec = 64.0 / (atlas_ms / 1000.0).max(1e-6);

    let ptex = r#"{"name":"steel","nodes":[{"name":"fbm","type":"fbm2","parameters":{"scale_x":4.0}},{"name":"Material","type":"material","parameters":{"metallic":0.9,"roughness":0.3}}],"connections":[{"from":"fbm","from_port":0,"to":"Material","to_port":2}]}"#;
    let t_ptex = Instant::now();
    for _ in 0..100 {
        let _ = parse_ptex_str("steel", ptex)?;
    }
    let ptex_us = (t_ptex.elapsed().as_secs_f64() * 1_000_000.0) / 100.0;

    let tmp_dir = std::env::temp_dir().join(format!(
        "aether_bench_p4_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let mut scene = UnifiedScene::new("Phase4Bench");
    for i in 0..32 {
        scene.spawn(format!("e_{i:02}"));
    }
    let payload = SaveGamePayload {
        scene,
        input_profile: InputProfile::default(),
        custom_data: BTreeMap::new(),
    };
    let t_sw = Instant::now();
    let (save_path, _) = write_save_slot_atomic(&tmp_dir, "slot0", "Slot 0", 12.0, "h0", payload)?;
    let write_ms = t_sw.elapsed().as_secs_f64() * 1000.0;
    let bytes = fs::metadata(&save_path).map(|m| m.len()).unwrap_or(0);
    let t_sl = Instant::now();
    let loaded = load_save_slot_verified(&tmp_dir, "slot0")?;
    let load_ms = t_sl.elapsed().as_secs_f64() * 1000.0;
    let _ = fs::remove_dir_all(&tmp_dir);

    let pass = merged.triangle_count() > 100
        && glb.len() > 1024
        && parry_tris > 100
        && hits == 1000
        && packed.manifest.regions.len() == 64
        && loaded.payload.scene.entities.len() == 32;

    Ok(json!({
        "pass": pass,
        "greybox_csg": {
            "triangles": merged.triangle_count(),
            "mesh_gen_ms": mesh_gen_ms,
            "glb_export_ms": glb_export_ms,
            "glb_bytes": glb.len(),
            "parry_triangles": parry_tris,
            "parry_raycast_us": parry_ray_us,
        },
        "atlas_pack": {
            "sprites": 64,
            "width": packed.width,
            "height": packed.height,
            "ms": atlas_ms,
            "sprites_per_sec": sprites_per_sec,
            "occupancy_ratio": packed.manifest.occupancy_ratio,
        },
        "ptex_import": {
            "parse_us": ptex_us,
        },
        "save_slot": {
            "write_ms": write_ms,
            "load_ms": load_ms,
            "bytes": bytes,
        }
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: aether-bench <preflight|audit-retained|compare|fg-quality|pipeline-subsystems> [args...]");
        return ExitCode::from(2);
    }
    match args[0].as_str() {
        "preflight" => {
            if args.len() != 4 {
                eprintln!("usage: aether-bench preflight <contract.json> <left.json> <right.json>");
                return ExitCode::from(2);
            }
            let result = match run_preflight(Path::new(&args[1]), Path::new(&args[2]), Path::new(&args[3])) {
                Ok(v) => v,
                Err(e) => json!({ "eligible": false, "runs": [], "errors": [e] }),
            };
            println!("{}", serde_json::to_string_pretty(&result).unwrap());
            if result["eligible"].as_bool() == Some(true) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        "audit-retained" => {
            if args.len() != 2 {
                eprintln!("usage: aether-bench audit-retained <evidence-dir>");
                return ExitCode::from(2);
            }
            match run_audit_retained(Path::new(&args[1])) {
                Ok(v) => {
                    println!("{}", serde_json::to_string_pretty(&v).unwrap());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("audit-retained error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "compare" => match cmd_compare(&args[1..]) {
            Ok(v) => {
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("compare error: {e}");
                ExitCode::from(1)
            }
        },
        "fg-quality" => {
            if args.len() != 3 {
                eprintln!("usage: aether-bench fg-quality <capture-dir> <report.json>");
                return ExitCode::from(2);
            }
            match run_fg_quality(Path::new(&args[1]), Path::new(&args[2])) {
                Ok(v) => {
                    println!("{}", serde_json::to_string_pretty(&v).unwrap());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("fg-quality error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "pipeline-subsystems" | "subsystems" => match run_pipeline_subsystems() {
            Ok(v) => {
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
                if v["pass"].as_bool() == Some(true) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(e) => {
                eprintln!("pipeline-subsystems error: {e}");
                ExitCode::from(1)
            }
        },
        "phase4" => match run_phase4_bench() {
            Ok(v) => {
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
                if v["pass"].as_bool() == Some(true) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(e) => {
                eprintln!("phase4 error: {e}");
                ExitCode::from(1)
            }
        },
        other => {
            eprintln!("unknown subcommand '{other}'; expected preflight, audit-retained, compare, fg-quality, pipeline-subsystems, or phase4");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aether_bench_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_contract() -> Value {
        let ticks = json!([30, 31]);
        let frame_digest = sha256_bytes(json_text(&ticks).as_bytes());
        let off = json!({"enabled": false, "algorithm": "off", "parameters": {}});
        let mut facts = Map::new();
        for (group, fields) in GROUPS {
            let mut g = Map::new();
            for f in *fields {
                let val = if f.ends_with("_sha256") {
                    json!(sha256_bytes(f.as_bytes()))
                } else {
                    json!("fixture-value")
                };
                g.insert((*f).into(), val);
            }
            facts.insert((*group).into(), Value::Object(g));
        }
        facts["workload"]["warmup_ticks"] = json!(30);
        facts["workload"]["measured_ticks"] = json!(2);
        facts["workload"]["simulation_hz"] = json!(60);
        facts["workload"]["frame_ids_sha256"] = json!(frame_digest);
        facts["assets"]["triangle_count"] = json!(1);
        facts["lighting"]["environment"] = off.clone();
        facts["lighting"]["direct_lights"] = json!([]);
        facts["lighting"]["ambient_lights"] = json!([]);
        facts["lighting"]["sky_background"] = json!({"mode": "solid", "linear_rgb": [0, 0, 0]});
        facts["color"]["reference_white_nits"] = json!(100);
        facts["color"]["exposure"] = json!(1);
        facts["targets"]["render_px"] = json!([2, 2]);
        facts["targets"]["output_px"] = json!([2, 2]);
        facts["targets"]["dynamic_resolution"] = json!(false);
        facts["image"]["capture_ticks"] = json!([30]);
        facts["image"]["dimensions_px"] = json!([2, 2]);
        facts["image"]["pixel_format"] = json!("rgba16f-le");
        facts["image"]["channels"] = json!(["R", "G", "B", "A"]);
        facts["presentation"]["vsync"] = json!(false);
        facts["presentation"]["entry"] = json!("before-submit");
        facts["presentation"]["exit"] = json!("after-resolve");
        facts["timing"]["unit"] = json!("ns");
        facts["timing"]["frame_ids_sha256"] = json!(frame_digest);
        facts["timing"]["valid_ticks"] = json!(2);
        facts["timing"]["queue_coverage"] = json!(["graphics"]);
        facts["timing"]["presentation_included"] = json!(false);
        let mut eff = Map::new();
        for name in EFFECTS {
            eff.insert((*name).into(), off.clone());
        }
        facts.insert("effects".into(), Value::Object(eff));
        json!({"schema": CONTRACT, "facts": Value::Object(facts)})
    }

    fn put_bytes(root: &Path, name: &str, bytes: &[u8]) -> Value {
        fs::write(root.join(name), bytes).unwrap();
        json!({"path": name, "sha256": sha256_bytes(bytes)})
    }

    fn put_json(root: &Path, name: &str, val: &Value) -> Value {
        put_bytes(root, name, json_text(val).as_bytes())
    }

    fn make_run_receipt(root: &Path, run: &str, facts: &Value, ticks: &[i64], image_bytes: usize) -> PathBuf {
        let base = root.join(run);
        fs::create_dir_all(&base).unwrap();
        let build = sha256_bytes(run.as_bytes());
        let pres_entry = facts["presentation"]["entry"].clone();
        let pres_exit = facts["presentation"]["exit"].clone();
        let pres_frames: Vec<Value> = ticks
            .iter()
            .map(|&t| json!({"tick": t, "entry": pres_entry, "exit": pres_exit}))
            .collect();
        let time_frames: Vec<Value> = ticks
            .iter()
            .map(|&t| json!({"tick": t, "start_ns": t, "end_ns": t + 1}))
            .collect();
        let mut obs = Map::new();
        for (role, groups) in ROLES {
            let payload = match *role {
                "state" => put_bytes(&base, "state-payload", format!("capture state {run}").as_bytes()),
                "image" => put_bytes(&base, "image-payload", &vec![0u8; image_bytes]),
                "presentation" => put_json(
                    &base,
                    "presentation-payload",
                    &json!({"schema": "aether.render-presentation/1", "run_id": run, "frames": pres_frames}),
                ),
                "timing" => put_json(
                    &base,
                    "timing-payload",
                    &json!({"schema": "aether.render-timestamps/1", "run_id": run, "frames": time_frames}),
                ),
                _ => unreachable!(),
            };
            let mut rf = Map::new();
            for g in *groups {
                rf.insert((*g).into(), facts[*g].clone());
            }
            let record = json!({
                "schema": OBSERVATION,
                "run_id": run,
                "engine": run,
                "build_sha256": build,
                "role": role,
                "payload": payload,
                "facts": Value::Object(rf),
            });
            obs.insert((*role).into(), put_json(&base, &format!("{role}.json"), &record));
        }
        put_json(
            &base,
            "run.json",
            &json!({
                "schema": RECEIPT,
                "run_id": run,
                "engine": run,
                "build_sha256": build,
                "observations": Value::Object(obs),
            }),
        );
        base.join("run.json")
    }

    #[test]
    fn preflight_mirrors_all_six_python_test_cases() {
        let root = temp_dir("preflight");
        let contract = make_contract();
        put_json(&root, "contract.json", &contract);
        let cpath = root.join("contract.json");

        let left = make_run_receipt(&root, "left", &contract["facts"], &[30, 31], 32);
        let right = make_run_receipt(&root, "right", &contract["facts"], &[30, 31], 32);
        let ok = run_preflight(&cpath, &left, &right).unwrap();
        assert_eq!(ok["eligible"], true, "{ok}");

        let mut wrong_eff = contract["facts"].clone();
        wrong_eff["effects"]["bloom"] = json!({"enabled": true, "algorithm": "bloom/1", "parameters": {"gain": 0.4}});
        let l2 = make_run_receipt(&root, "left2", &wrong_eff, &[30, 31], 32);
        let r2 = make_run_receipt(&root, "right2", &wrong_eff, &[30, 31], 32);
        let res2 = run_preflight(&cpath, &l2, &r2).unwrap();
        assert_eq!(res2["eligible"], false);
        let bloom_errs = res2["errors"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.as_str().unwrap().contains("effects.bloom.enabled"))
            .count();
        assert_eq!(bloom_errs, 2);

        let mut missing_fog = contract["facts"].clone();
        missing_fog["effects"].as_object_mut().unwrap().remove("fog");
        let l3 = make_run_receipt(&root, "left3", &missing_fog, &[30, 31], 32);
        let res3 = run_preflight(&cpath, &l3, &right).unwrap();
        assert_eq!(res3["eligible"], false);
        assert!(res3["errors"][0].as_str().unwrap().contains("missing ['fog']"));

        let r_ticks = make_run_receipt(&root, "right_ticks", &contract["facts"], &[30, 32], 32);
        let e4a = run_preflight(&cpath, &left, &r_ticks).unwrap();
        assert!(e4a["errors"][0].as_str().unwrap().contains("exact ordered measured ticks"));
        let r_img = make_run_receipt(&root, "right_img", &contract["facts"], &[30, 31], 30);
        let e4b = run_preflight(&cpath, &left, &r_img).unwrap();
        assert!(e4b["errors"][0].as_str().unwrap().contains("Readback byte count"));
        let r_tamper = make_run_receipt(&root, "right_tamper", &contract["facts"], &[30, 31], 32);
        fs::write(r_tamper.parent().unwrap().join("image-payload"), vec![1u8; 32]).unwrap();
        let e4c = run_preflight(&cpath, &left, &r_tamper).unwrap();
        assert!(e4c["errors"][0].as_str().unwrap().contains("SHA-256 mismatch"));

        let mut bad_bound = contract["facts"].clone();
        bad_bound["presentation"]["exit"] = json!("compositor");
        bad_bound["timing"]["begin"] = json!("inside-post");
        let r5 = make_run_receipt(&root, "right5", &bad_bound, &[30, 31], 32);
        let res5 = run_preflight(&cpath, &left, &r5).unwrap();
        assert_eq!(res5["eligible"], false);
        let errs5 = res5["errors"].as_array().unwrap();
        assert!(errs5.iter().any(|e| e.as_str().unwrap().contains("presentation.exit")));
        assert!(errs5.iter().any(|e| e.as_str().unwrap().contains("timing.begin")));

        put_json(&root, "legacy.json", &json!({"scenarios": []}));
        let res6a = run_preflight(&cpath, &left, &root.join("legacy.json")).unwrap();
        assert!(res6a["errors"][0].as_str().unwrap().contains("unsupported receipt"));
        let res6b = run_preflight(&cpath, &left, &left).unwrap();
        assert!(res6b["errors"][0].as_str().unwrap().contains("independent observations"));

        let _ = fs::remove_dir_all(&root);
    }

    fn write_test_png(path: &Path, w: u32, h: u32, color_type: png::ColorType, data: &[u8]) {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(color_type);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(data).unwrap();
        }
        fs::write(path, out).unwrap();
    }

    fn f32_to_f16_le(v: f32) -> [u8; 2] {
        if v == 0.0 {
            return 0u16.to_le_bytes();
        }
        if v.is_nan() {
            return 0x7E00u16.to_le_bytes();
        }
        let bits = v.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        let exp = (((bits >> 23) & 0xFF) as i32 - 112).clamp(1, 30) as u16;
        let frac = ((bits >> 13) & 0x03FF) as u16;
        (sign | (exp << 10) | frac).to_le_bytes()
    }

    #[test]
    fn compare_mirrors_alignment_mask_and_rgba16f_clipping_tests() {
        let (w, h) = (32, 24);
        let mut rgb = Vec::with_capacity(w * h);
        for _ in 0..h {
            for x in 0..w {
                let v = x as f32 / (w - 1) as f32;
                rgb.push([v, v, v]);
            }
        }
        let reference = ImageRgb { width: w, height: h, rgb };
        let exact = score_sdr(&reference, &reference, None).unwrap();
        assert!((exact["display_luma_ssim"].as_f64().unwrap() - 1.0).abs() < 1e-12);
        assert!(exact["linear_display_rgb_psnr_db"].is_null());

        let dimmed = ImageRgb {
            width: w,
            height: h,
            rgb: reference.rgb.iter().map(|p| [p[0] * 0.8, p[1] * 0.8, p[2] * 0.8]).collect(),
        };
        let d_stats = score_sdr(&reference, &dimmed, None).unwrap();
        assert!(d_stats["display_luma_ssim"].as_f64().unwrap() < 0.99);
        assert!(d_stats["linear_display_rgb_rmse"].as_f64().unwrap() > 0.05);

        let mut rolled_rgb = vec![[0.0f32; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                rolled_rgb[y * w + (x + 8) % w] = reference.rgb[y * w + x];
            }
        }
        let rolled = ImageRgb { width: w, height: h, rgb: rolled_rgb };
        let r_stats = score_sdr(&reference, &rolled, None).unwrap();
        assert!(r_stats["display_luma_ssim"].as_f64().unwrap() < 0.99);
        assert!(r_stats["linear_display_rgb_rmse"].as_f64().unwrap() > 0.05);

        let root = temp_dir("compare");
        let mut rgba = vec![255u8; w * h * 4];
        for y in 0..8 {
            for x in 0..w {
                rgba[(y * w + x) * 4 + 3] = 0;
            }
        }
        let alpha_only: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        let matte = root.join("mask.png");
        let capture = root.join("frame.png");
        write_test_png(&matte, w as u32, h as u32, png::ColorType::Grayscale, &alpha_only);
        write_test_png(&capture, w as u32, h as u32, png::ColorType::Rgba, &rgba);
        let mask = read_mask_png(&matte).unwrap();
        assert!(read_compare_png(&capture, None).is_err());
        let a = read_compare_png(&capture, Some(&mask)).unwrap();
        let mut b = a.clone();
        for i in 0..w * h {
            if !mask.bits[i] {
                b.rgb[i] = [0.0; 3];
            }
        }
        let m_res = score_sdr(&a, &b, Some(&mask)).unwrap();
        assert!((m_res["display_luma_ssim"].as_f64().unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(m_res["evaluated_pixels"], 16 * 32);
        assert_eq!(m_res["ssim_centers"], 6 * 22);
        assert_eq!(m_res["identical_pixels"], true);
        assert_eq!(score_hdr(&a, &b, Some(&mask)).unwrap()["identical_pixels"], true);
        b.rgb[12 * w + 15] = [0.0; 3];
        assert!(score_sdr(&a, &b, Some(&mask)).unwrap()["display_luma_ssim"].as_f64().unwrap() < 1.0);
        assert_eq!(score_hdr(&a, &b, Some(&mask)).unwrap()["identical_pixels"], false);

        rgba[(10 * w + 10) * 4 + 3] = 254;
        write_test_png(&capture, w as u32, h as u32, png::ColorType::Rgba, &rgba);
        assert!(read_compare_png(&capture, Some(&mask)).is_err());
        let bad_alpha: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        write_test_png(&matte, w as u32, h as u32, png::ColorType::Grayscale, &bad_alpha);
        assert!(read_mask_png(&matte).is_err());

        let (hw, hh) = (24usize, 16usize);
        let mut raw_bytes = Vec::with_capacity(hw * hh * 8);
        for y in 0..hh {
            for x in 0..hw {
                let px = if (4..8).contains(&y) && (3..6).contains(&x) {
                    [0.25f32, 2.0, 4.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0]
                };
                for c in px {
                    raw_bytes.extend_from_slice(&f32_to_f16_le(c));
                }
            }
        }
        let raw_path = root.join("render.rgba16f");
        fs::write(&raw_path, &raw_bytes).unwrap();
        let rendered = read_compare_hdr(&raw_path, Some([hw, hh]), None).unwrap();
        let clipped_img = ImageRgb {
            width: hw,
            height: hh,
            rgb: rendered
                .rgb
                .iter()
                .map(|p| [p[0].min(1.0), p[1].min(1.0), p[2].min(1.0)])
                .collect(),
        };
        let clipped = score_hdr(&rendered, &clipped_img, None).unwrap();
        assert_eq!(clipped["reference_pixels_above_one"], 12);
        assert_eq!(clipped["candidate_pixels_above_one"], 0);
        assert!(clipped["linear_scene_rgb_rmse"].as_f64().unwrap() > 0.0);
        assert!(read_compare_hdr(&raw_path, Some([12, 16]), None).is_err());

        let nan_le = f32_to_f16_le(f32::NAN);
        raw_bytes[2] = nan_le[0];
        raw_bytes[3] = nan_le[1];
        fs::write(&raw_path, &raw_bytes).unwrap();
        assert!(read_compare_hdr(&raw_path, Some([hw, hh]), None).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
