//! Snapshot, idempotence, dry-run, and exit-code coverage for `aether-asset`.
//! Fixtures are written in the test. No checked-in binaries.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aether_assetkit::{run, Output, SCHEMA};
use aether_validate::{validate_project, ValidateOptions};
use serde_json::Value;

static N: AtomicU64 = AtomicU64::new(0);

fn scratch(name: &str) -> PathBuf {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("aether-assetkit-{name}-{}-{n}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

fn json_of(output: &Output) -> Value {
    assert!(output.json, "{}", output.body);
    serde_json::from_str(&output.body).unwrap_or_else(|err| {
        panic!("{err} in {}", output.body);
    })
}

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, body).unwrap();
    path
}

fn file_count(dir: &Path) -> usize {
    let mut n = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        n += 1;
        if entry.file_type().unwrap().is_dir() {
            n += file_count(&entry.path());
        }
    }
    n
}

fn normalize(text: &str, dir: &Path) -> String {
    // Windows paths arrive JSON-escaped (doubled backslashes); scrub both
    // spellings and use forward slashes so one snapshot serves every OS.
    let raw = dir.display().to_string();
    let escaped = raw.replace('\\', "\\\\");
    let mut out = text
        .replace(&escaped, "ASSET")
        .replace(&raw, "ASSET")
        .replace("\r\n", "\n");
    let mut from = 0;
    while let Some(found) = out[from..].find("ASSET\\\\") {
        let at = from + found;
        let end = out[at..].find('"').map(|n| at + n).unwrap_or(out.len());
        let fixed = out[at..end].replace("\\\\", "/");
        from = at + fixed.len();
        out.replace_range(at..end, &fixed);
    }
    out
}

fn expect_snapshot(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing snapshot {} — rerun with UPDATE_SNAPSHOTS=1",
            path.display()
        )
    });
    assert_eq!(actual, expected.replace("\r\n", "\n"), "snapshot {name}");
}

const TRI: &str = "\
v 0.000000 0.000000 0.000000
v 1.000000 0.000000 0.000000
v 0.000000 1.000000 0.000000
f 1 2 3
";

const DEGENERATE: &str = "\
v 0.000000 0.000000 0.000000
v 1.000000 0.000000 0.000000
v 0.000000 1.000000 0.000000
v 0.000000 0.000000 0.000000
v 1.000000 0.000000 0.000000
v 0.500000 0.000000 0.000000
f 1 2 3
f 4 5 6
";

const TALL_Y: &str = "\
v 0.000000 0.000000 0.000000
v 1.000000 0.000000 0.000000
v 0.000000 1000.000000 0.000000
f 1 2 3
";

const TALL_Z: &str = "\
v 0.000000 0.000000 0.000000
v 1.000000 0.000000 0.000000
v 0.000000 0.100000 0.000000
v 0.000000 0.000000 10.000000
f 1 2 3
f 1 3 4
";

const GLTF: &str = r#"{
  "asset": {"version": "2.0"},
  "scene": 0,
  "scenes": [{"nodes": [0]}],
  "nodes": [{"mesh": 0, "name": "Tri"}],
  "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
  "accessors": [
    {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
    {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
  ],
  "bufferViews": [
    {"buffer": 0, "byteOffset": 0, "byteLength": 36},
    {"buffer": 0, "byteOffset": 36, "byteLength": 6}
  ],
  "buffers": [{"byteLength": 42, "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIA"}]
}
"#;

#[test]
fn inspect_and_plan_snapshots() {
    let dir = scratch("snap");
    let asset = write(&dir, "SM_Tri.obj", TRI);
    let inspected = run(&args(&["inspect", &asset.display().to_string(), "--json"]));
    assert_eq!(inspected.code, 0, "{}", inspected.body);
    let doc = json_of(&inspected);
    assert_eq!(doc["schema"], SCHEMA);
    assert_eq!(doc["command"], "inspect");
    assert_eq!(doc["type"], "mesh");
    assert!(doc["triangles"].as_u64().unwrap() >= 1);
    assert!(doc["vertices"].as_u64().unwrap() >= 3);
    assert_eq!(doc["derived_key"].as_str().unwrap().len(), 64);
    assert_eq!(doc["report"]["schema"], "aether.diag.v1");
    assert!(doc["settings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| { row["field"] == "scale" && row["source"] == "default" }));
    expect_snapshot("inspect_tri.json", &normalize(&inspected.body, &dir));

    write(&dir, "SM_Open.obj", DEGENERATE);
    let planned = run(&args(&["plan", &dir.display().to_string(), "--json"]));
    assert_eq!(planned.code, 1, "{}", planned.body);
    let plan = json_of(&planned);
    assert_eq!(plan["schema"], SCHEMA);
    assert_eq!(plan["command"], "plan");
    let kinds: Vec<&str> = plan["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"import"), "{kinds:?}");
    assert!(kinds.contains(&"fix"), "{kinds:?}");
    assert!(kinds.contains(&"lod"), "{kinds:?}");
    assert_eq!(plan["report"]["schema"], "aether.diag.v1");
    expect_snapshot("plan_project.json", &normalize(&planned.body, &dir));
}

#[test]
fn gltf_triangle_count_reaches_validate() {
    let dir = scratch("gltf");
    write(&dir, "SM_Box.gltf", GLTF);
    write(
        &dir,
        "aether.rules.json",
        r#"{"schema":"aether.rules.v1","budgets":{"mesh.tris.max":{"default":0,"prop":0},"lod.min_levels":1}}"#,
    );
    let asset = dir.join("SM_Box.gltf");
    let inspected = run(&args(&["inspect", &asset.display().to_string(), "--json"]));
    assert_eq!(inspected.code, 0, "{}", inspected.body);
    let doc = json_of(&inspected);
    assert!(
        doc["triangles"].as_u64().unwrap() >= 1,
        "{}",
        inspected.body
    );

    let validated = run(&args(&["validate", &dir.display().to_string(), "--json"]));
    assert_eq!(validated.code, 1, "{}", validated.body);
    let report = json_of(&validated);
    let codes: Vec<&str> = report["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(
        codes.contains(&"AE-VAL-0201"),
        "glTF triangles stayed unset: {codes:?} {}",
        validated.body
    );
}

#[test]
fn validate_matches_aether_validate_without_gltf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/validate_project");
    let output = run(&args(&["validate", &root.display().to_string(), "--json"]));
    assert_eq!(output.code, 1, "{}", output.body);
    let doc = json_of(&output);
    let lib = validate_project(&ValidateOptions {
        project: root,
        rules: None,
        changed_since: None,
    })
    .unwrap();
    assert_eq!(doc["report"], serde_json::to_value(&lib).unwrap());
}

#[test]
fn import_is_idempotent_and_dry_run_writes_nothing() {
    let dir = scratch("import");
    let asset = write(&dir, "SM_Crate.obj", TRI);
    let dry = run(&args(&[
        "import",
        &asset.display().to_string(),
        "--preset",
        "hero",
        "--dry-run",
        "--json",
    ]));
    assert_eq!(dry.code, 0, "{}", dry.body);
    assert_eq!(file_count(&dir), 1, "dry-run created a file");
    assert!(json_of(&dry)["dry_run"].as_bool().unwrap());

    let first = run(&args(&[
        "import",
        &asset.display().to_string(),
        "--preset",
        "hero",
        "--json",
    ]));
    assert_eq!(first.code, 0, "{}", first.body);
    let meta_path = asset.display().to_string() + ".aether.meta";
    let once = fs::read(&meta_path).unwrap();
    let doc = json_of(&first);
    assert_eq!(doc["asset_id"].as_str().unwrap().len(), 36);
    assert_eq!(doc["source_hash"].as_str().unwrap().len(), 64);
    let meta: Value = serde_json::from_slice(&once).unwrap();
    assert_eq!(meta["import_settings"]["preset"], "hero");

    let second = run(&args(&[
        "import",
        &asset.display().to_string(),
        "--preset",
        "hero",
        "--json",
    ]));
    assert_eq!(second.code, 0, "{}", second.body);
    let twice = fs::read(&meta_path).unwrap();
    assert_eq!(once, twice, "second import changed the sidecar");
    assert_eq!(json_of(&first)["asset_id"], json_of(&second)["asset_id"]);
    assert_eq!(
        json_of(&first)["source_hash"],
        json_of(&second)["source_hash"]
    );
    assert_eq!(
        json_of(&first)["derived_key"],
        json_of(&second)["derived_key"]
    );
}

#[test]
fn fix_applies_real_fixes_and_skips_the_rest() {
    let dir = scratch("fix");
    write(&dir, "SM_Deg.obj", DEGENERATE);
    write(&dir, "SM_Tall.obj", TALL_Y);
    write(&dir, "SM_ZUp.obj", TALL_Z);
    write(&dir, "T_Dark.ppm", "P3\n1 1\n255\n10 10 10\n");
    write(&dir, "T_Metal_M.ppm", "P3\n1 1\n255\n128 0 0\n");
    let before = file_count(&dir);
    let deg = fs::read(dir.join("SM_Deg.obj")).unwrap();
    let dry = run(&args(&[
        "fix",
        &dir.display().to_string(),
        "--dry-run",
        "--json",
    ]));
    assert_eq!(file_count(&dir), before, "fix --dry-run wrote a file");
    assert_eq!(fs::read(dir.join("SM_Deg.obj")).unwrap(), deg);
    let dry_doc = json_of(&dry);
    assert!(dry_doc["dry_run"].as_bool().unwrap());
    let dry_applied: Vec<&str> = dry_doc["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["fix"].as_str().unwrap())
        .collect();
    assert!(
        dry_applied.contains(&"generate_lods"),
        "dry-run should plan lods, got {dry_applied:?}\n{}",
        dry.body
    );
    assert!(
        dry_applied.contains(&"build_collision"),
        "dry-run should plan collision, got {dry_applied:?}\n{}",
        dry.body
    );

    let fixed = run(&args(&["fix", &dir.display().to_string(), "--json"]));
    assert_eq!(fixed.code, 0, "{}", fixed.body);
    let doc = json_of(&fixed);
    let applied: Vec<&str> = doc["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["fix"].as_str().unwrap())
        .collect();
    for kind in [
        "drop_degenerate_tris",
        "rescale_to_meters",
        "rotate_up_axis",
        "adjust_albedo_levels",
        "snap_metalness",
    ] {
        assert!(
            applied.contains(&kind),
            "missing {kind} in {applied:?}\n{}",
            fixed.body
        );
    }
    assert!(
        applied.contains(&"generate_lods"),
        "missing generate_lods in {applied:?}\n{}",
        fixed.body
    );
    assert!(
        applied.contains(&"build_collision"),
        "missing build_collision in {applied:?}\n{}",
        fixed.body
    );
    assert!(
        dir.join("SM_Deg_LOD1.obj").is_file(),
        "LOD1 was not written"
    );
    assert!(
        dir.join("SM_Deg_LOD2.obj").is_file(),
        "LOD2 was not written"
    );
    assert!(
        dir.join("SM_Tall.obj.collision.json").is_file(),
        "collision sidecar was not written"
    );
    let again = run(&args(&["validate", &dir.display().to_string(), "--json"]));
    let again_doc = json_of(&again);
    let codes: Vec<&str> = again_doc["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    for gone in [
        "AE-VAL-0402",
        "AE-VAL-0403",
        "AE-VAL-0404",
        "AE-VAL-0301",
        "AE-VAL-0303",
    ] {
        assert!(!codes.contains(&gone), "{gone} still present in {codes:?}");
    }
}

#[test]
fn exit_codes_cover_ok_errors_and_usage() {
    let dir = scratch("exit");
    write(&dir, "SM_Ok.obj", TRI);
    let ok = run(&args(&["validate", &dir.display().to_string(), "--json"]));
    assert_eq!(ok.code, 0, "{}", ok.body);
    assert!(json_of(&ok)["ok"].as_bool().unwrap());

    write(&dir, "SM_Bad.obj", DEGENERATE);
    let errors = run(&args(&["validate", &dir.display().to_string(), "--json"]));
    assert_eq!(errors.code, 1, "{}", errors.body);
    assert!(!json_of(&errors)["ok"].as_bool().unwrap());

    let missing = run(&args(&["inspect", "/no/such/asset.obj", "--json"]));
    assert_eq!(missing.code, 2, "{}", missing.body);
    assert_eq!(json_of(&missing)["schema"], SCHEMA);
    assert_eq!(json_of(&missing)["report"]["schema"], "aether.diag.v1");

    assert_eq!(run(&args(&["import", "/no/such/asset.obj"])).code, 2);
    assert_eq!(run(&args(&["fix", "/no/such/project"])).code, 2);
    assert_eq!(
        run(&args(&[
            "plan",
            &dir.join("SM_Ok.obj").display().to_string()
        ]))
        .code,
        2
    );
    assert_eq!(
        run(&args(&["validate", &dir.display().to_string(), "--nope"])).code,
        2
    );
    assert_eq!(
        run(&args(&[
            "validate",
            &dir.display().to_string(),
            "--changed-since"
        ]))
        .code,
        2
    );
    assert_eq!(run(&args(&["nope", "x"])).code, 2);
    assert_eq!(run(&args(&["--help"])).code, 0);

    let bad_rev = run(&args(&[
        "validate",
        &dir.display().to_string(),
        "--changed-since",
        "not-a-rev",
        "--json",
    ]));
    assert_eq!(bad_rev.code, 2, "{}", bad_rev.body);
}

#[test]
fn json_paths_are_project_relative_with_forward_slashes_from_any_spelling() {
    let dir = scratch("paths");
    write(&dir, "aether.rules.json", r#"{"schema":"aether.rules.v1"}"#);
    write(&dir, "props/SM_Tri.obj", TRI);
    write(&dir, "props/SM_Deg.obj", DEGENERATE);
    let abs = dir.display().to_string();
    let spellings = [
        abs.clone(),
        format!("{abs}{}", std::path::MAIN_SEPARATOR),
        format!("{abs}{}.", std::path::MAIN_SEPARATOR),
    ];
    let mut bodies = Vec::new();
    for cmd in ["validate", "plan", "fix"] {
        let mut first: Option<String> = None;
        for spelling in &spellings {
            let mut argv = vec![cmd, spelling.as_str(), "--json"];
            if cmd == "fix" {
                argv.push("--dry-run");
            }
            let out = run(&args(&argv));
            assert!(!out.body.contains(&abs), "{cmd} leaked the checkout path:\n{}", out.body);
            assert!(!out.body.contains("\\\\"), "{cmd} printed a backslash path:\n{}", out.body);
            match &first {
                None => first = Some(out.body),
                Some(prev) => assert_eq!(prev, &out.body, "{cmd} differs by path spelling"),
            }
        }
        bodies.push(first.unwrap());
    }
    assert!(bodies[0].contains("props/SM_Deg.obj"), "{}", bodies[0]);
    let inspect = run(&args(&["inspect", &dir.join("props").join("SM_Tri.obj").display().to_string(), "--json"]));
    assert_eq!(json_of(&inspect)["asset"], "props/SM_Tri.obj");
}
