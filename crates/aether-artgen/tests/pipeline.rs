use std::fs;
use std::path::PathBuf;
use std::process::id;

use aether_artgen::cli::run;
use aether_core::asset_meta::AssetRegistry;
use aether_validate::{validate_project, ValidateOptions};

fn dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("aether-artgen-{name}-{}", id()))
}

fn args(dir: &std::path::Path, extra: &[&str]) -> Vec<String> {
    let mut out = vec![
        "material".into(),
        "--from".into(),
        "neon yard".into(),
        "--out".into(),
        dir.display().to_string(),
        "--size".into(),
        "32".into(),
        "--seed".into(),
        "4".into(),
        "--name".into(),
        "Yard".into(),
        "--json".into(),
    ];
    out.extend(extra.iter().map(|s| (*s).to_string()));
    out
}

fn hash_of(body: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    value["hash"].as_str().unwrap().to_string()
}

#[test]
fn prompt_hash_is_stable_and_seed_changes_it() {
    let a = dir("a");
    let b = dir("b");
    let c = dir("c");
    let _ = fs::remove_dir_all(&a);
    let _ = fs::remove_dir_all(&b);
    let _ = fs::remove_dir_all(&c);
    let first = run(&args(&a, &[]));
    let second = run(&args(&b, &[]));
    assert_eq!(first.code, 0, "{}", first.body);
    assert_eq!(hash_of(&first.body), hash_of(&second.body));
    let mut other = args(&c, &[]);
    let seed = other.iter().position(|s| s == "--seed").unwrap();
    other[seed + 1] = "5".into();
    let third = run(&other);
    assert_eq!(third.code, 0, "{}", third.body);
    assert_ne!(hash_of(&first.body), hash_of(&third.body));
    let _ = fs::remove_dir_all(&a);
    let _ = fs::remove_dir_all(&b);
    let _ = fs::remove_dir_all(&c);
}

#[test]
fn generated_material_passes_validate_and_records_presets() {
    let root = dir("val");
    let _ = fs::remove_dir_all(&root);
    let out = run(&args(&root, &["--convention", "opengl"]));
    assert_eq!(out.code, 0, "{}", out.body);
    let value: serde_json::Value = serde_json::from_str(&out.body).unwrap();
    assert_eq!(value["schema"], "aether.artgen.v1");
    assert_eq!(value["report"]["schema"], "aether.diag.v1");
    assert_eq!(value["ok"], true);
    let report = validate_project(&ValidateOptions {
        project: root.clone(),
        rules: None,
        changed_since: None,
    })
    .unwrap();
    assert!(
        report.ok,
        "{}",
        report
            .diagnostics
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    );
    let orm = AssetRegistry::validate_meta_file(&root.join("T_Yard_ORM.ppm.aether.meta")).unwrap();
    assert_eq!(
        orm.import_settings
            .get("color_space")
            .and_then(|v| v.as_str()),
        Some("linear")
    );
    assert_eq!(
        orm.import_settings
            .get("channel_role")
            .and_then(|v| v.as_str()),
        Some("orm")
    );
    let normal = AssetRegistry::validate_meta_file(&root.join("T_Yard_N.ppm.aether.meta")).unwrap();
    let settings = &normal.import_settings["asset_settings"];
    assert_eq!(settings["preset"].as_str(), Some("normal_map"));
    assert_eq!(settings["flip_green"].as_bool(), Some(false));
    assert_eq!(settings["srgb"].as_bool(), Some(false));
    let albedo = AssetRegistry::validate_meta_file(&root.join("T_Yard.ppm.aether.meta")).unwrap();
    assert_eq!(
        albedo.import_settings["asset_settings"]["preset"].as_str(),
        Some("ui_texture")
    );
    assert_eq!(
        albedo
            .import_settings
            .get("color_space")
            .and_then(|v| v.as_str()),
        Some("srgb")
    );
    let doc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("M_Yard.artgen.json")).unwrap())
            .unwrap();
    assert_eq!(doc["schema"], "aether.material.v1");
    assert_eq!(doc["orm"]["g"], "roughness");
    assert_eq!(doc["orm"]["b"], "metallic");
    assert_eq!(doc["mip"]["albedo"]["srgb"], true);
    assert_eq!(doc["mip"]["orm"]["srgb"], false);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn style_profile_reports_deviation() {
    let root = dir("style");
    let _ = fs::remove_dir_all(&root);
    let style = root.join("style.json");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        &style,
        r#"{"schema":"aether.artbible.v1","name":"ink","palette":[[10,10,12],[20,20,24]],"max_deviation":0.01,"roughness":[0.4,0.8]}"#,
    )
    .unwrap();
    let out = run(&args(&root, &["--style", style.to_str().unwrap()]));
    assert_eq!(out.code, 0, "{}", out.body);
    let value: serde_json::Value = serde_json::from_str(&out.body).unwrap();
    let before = value["palette_deviation_before"].as_f64().unwrap();
    let after = value["palette_deviation_after"].as_f64().unwrap();
    assert!(after < before, "before {before} after {after}");
    let codes: Vec<&str> = value["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"AE-ART-0102"), "{codes:?}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn usage_exits_2() {
    let out = run(&["material".into(), "--json".into()]);
    assert_eq!(out.code, 2, "{}", out.body);
    let value: serde_json::Value = serde_json::from_str(&out.body).unwrap();
    assert_eq!(value["schema"], "aether.artgen.v1");
    assert_eq!(value["ok"], false);
}
