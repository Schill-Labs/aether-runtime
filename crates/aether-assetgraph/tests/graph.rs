use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use aether_assetgraph::{apply_move, load, migrate_guids, plan_move, run, ApplyOptions, AssetId};

struct Tmp(PathBuf);

impl Tmp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "aether-assetgraph-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_asset(root: &Path, rel: &str, kind: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, body).unwrap();
    let id = AssetId::deterministic_from_path(rel);
    let meta = format!(
        "{{\n  \"schema_version\": 1,\n  \"asset_id\": \"{id}\",\n  \"kind\": \"{kind}\",\n  \"source_hash\": \"0123456789abcdef\"\n}}\n"
    );
    let mut side = path.into_os_string();
    side.push(".aether.meta");
    fs::write(side, meta).unwrap();
}

fn fixture() -> Tmp {
    let tmp = Tmp::new("proj");
    let root = &tmp.0;
    for i in 0..8 {
        write_asset(root, &format!("assets/tex_{i:02}.png"), "texture", "png");
    }
    write_asset(
        root,
        "assets/mesh_00.gltf",
        "mesh",
        r#"{"asset":{"version":"2.0"},"images":[{"uri":"tex_00.png"}]}"#,
    );
    for i in 1..6 {
        write_asset(root, &format!("assets/mesh_{i:02}.glb"), "mesh", "glb");
    }
    for i in 0..3 {
        write_asset(root, &format!("assets/audio_{i:02}.wav"), "audio", "wav");
    }
    write_asset(
        root,
        "assets/mat_00.mat.json",
        "material",
        r#"{"schema":"aether.material.v1","textures":{"base_color":{"path":"assets/tex_00.png"},"normal":{"path":"assets/tex_01.png"}}}"#,
    );
    write_asset(
        root,
        "assets/mat_01.mat.json",
        "material",
        r#"{"schema":"aether.material.v1","textures":{"base_color":{"path":"assets/tex_02.png"}}}"#,
    );
    write_asset(
        root,
        "assets/mat_02.mat.json",
        "material",
        r#"{"schema":"aether.material.v1","textures":{"base_color":{"path":"assets/tex_03.png"}}}"#,
    );
    write_asset(
        root,
        "assets/mat_03.mat.json",
        "material",
        r#"{"schema":"aether.material.v1","textures":{"base_color":{"path":"assets/tex_04.png"}}}"#,
    );
    write_asset(
        root,
        "assets/prefab_00.prefab.json",
        "prefab",
        r#"{"schema":"aether.prefab.v1","meshes":[{"path":"assets/mesh_00.gltf"}],"prefabs":[{"path":"assets/prefab_01.prefab.json"}]}"#,
    );
    write_asset(
        root,
        "assets/prefab_01.prefab.json",
        "prefab",
        r#"{"schema":"aether.prefab.v1","meshes":[{"path":"assets/mesh_01.glb"}],"prefabs":[{"path":"assets/prefab_00.prefab.json"}]}"#,
    );
    write_asset(
        root,
        "assets/prefab_02.prefab.json",
        "prefab",
        r#"{"schema":"aether.prefab.v1","meshes":[{"path":"assets/mesh_02.glb"}]}"#,
    );
    write_asset(
        root,
        "assets/scene_00.scene.json",
        "scene",
        r#"{"schema":"aether.scene.v1","meshes":[{"path":"assets/mesh_00.gltf"},{"path":"Content/props/hero.glb"}],"materials":[{"path":"assets/mat_00.mat.json"}],"prefabs":[{"path":"assets/prefab_00.prefab.json"}],"audio":[{"path":"assets/audio_00.wav"}],"textures":[{"path":"assets/tex_00.png"}]}"#,
    );
    write_asset(
        root,
        "assets/scene_01.scene.json",
        "scene",
        r#"{"schema":"aether.scene.v1","meshes":[{"path":"assets/mesh_01.glb"}],"audio":[{"path":"assets/audio_01.wav"}],"textures":[{"path":"assets/gone.png"}]}"#,
    );
    write_asset(
        root,
        "assets/scene_02.scene.json",
        "scene",
        r#"{"schema":"aether.scene.v1","meshes":[{"path":"assets/mesh_03.glb"}],"materials":[{"path":"assets/mat_01.mat.json"}]}"#,
    );
    write_asset(root, "Content/props/hero.glb", "mesh", "glb");
    write_asset(root, "Content/textures/hero_bc.png", "texture", "png");
    write_asset(root, "Content/audio/ui.wav", "audio", "wav");
    fs::write(
        root.join("Content/library.json"),
        r#"{"version":1,"entries":[
            {"id":"props/hero.glb","name":"hero.glb","kind":"mesh","source":"Content/props/hero.glb","source_len":3,"source_mtime_ms":0,"thumbnail":"props/hero.png","parts":[{"name":"body","bounds_min":[0,0,0],"bounds_max":[1,1,1],"base_color":[1,1,1],"metallic":0,"roughness":1,"emissive":[0,0,0],"alpha_cutoff":0.5,"double_sided":false,"alpha_blend":false,"normal_scale":1,"textures":{"base_color":"content:textures/hero_bc.png#base_color"}}],"revision":1},
            {"id":"props/loose.png","name":"loose.png","kind":"texture","source":"","source_len":0,"source_mtime_ms":0,"thumbnail":"props/loose.png","revision":1}
        ]}"#,
    )
    .unwrap();
    tmp
}

fn paths_of(graph: &aether_assetgraph::Graph, ids: &[AssetId]) -> Vec<String> {
    let mut paths: Vec<String> = ids
        .iter()
        .map(|id| graph.get(id).unwrap().path.clone())
        .collect();
    paths.sort();
    paths
}

fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    walk(root, root, &mut out);
    out
}

#[test]
fn graph_over_thirty_asset_project() {
    let tmp = fixture();
    let graph = load(&tmp.0).unwrap();
    assert_eq!(
        graph.assets().len(),
        30,
        "path-only scenes still load into the graph"
    );
    assert_eq!(graph.edges().len(), 22);
    assert_eq!(graph.missing().len(), 1);
    assert!(graph.missing()[0].ref_path.ends_with("gone.png"));
    assert_eq!(graph.cycles().len(), 1);

    let tex = graph.lookup("assets/tex_00.png").unwrap();
    assert_eq!(
        paths_of(&graph, &graph.dependents(&tex)),
        vec![
            "assets/mat_00.mat.json".to_string(),
            "assets/mesh_00.gltf".to_string(),
            "assets/scene_00.scene.json".to_string(),
        ]
    );
    let scene = graph.lookup("assets/scene_00.scene.json").unwrap();
    assert_eq!(
        paths_of(&graph, &graph.dependencies(&scene)),
        vec![
            "Content/props/hero.glb".to_string(),
            "assets/audio_00.wav".to_string(),
            "assets/mat_00.mat.json".to_string(),
            "assets/mesh_00.gltf".to_string(),
            "assets/prefab_00.prefab.json".to_string(),
            "assets/tex_00.png".to_string(),
        ]
    );
    let hero = graph
        .get(&graph.lookup("Content/props/hero.glb").unwrap())
        .unwrap();
    assert_eq!(
        hero.sources,
        vec!["asset_meta".to_string(), "content".to_string()]
    );
    assert_eq!(
        paths_of(&graph, graph.orphans()),
        vec![
            "Content/audio/ui.wav".to_string(),
            "assets/audio_02.wav".to_string(),
            "assets/mat_02.mat.json".to_string(),
            "assets/mat_03.mat.json".to_string(),
            "assets/mesh_04.glb".to_string(),
            "assets/mesh_05.glb".to_string(),
            "assets/prefab_02.prefab.json".to_string(),
            "assets/tex_05.png".to_string(),
            "assets/tex_06.png".to_string(),
            "assets/tex_07.png".to_string(),
        ]
    );
    assert!(graph
        .report()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-REF-0001"));
    assert!(graph
        .report()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-REF-0003"));
    assert!(graph
        .report()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-REF-0007"));
    let cycle_paths = paths_of(&graph, &graph.cycles()[0][..graph.cycles()[0].len() - 1]);
    assert_eq!(
        cycle_paths,
        vec![
            "assets/prefab_00.prefab.json".to_string(),
            "assets/prefab_01.prefab.json".to_string(),
        ]
    );
}

#[test]
fn migrate_guids_is_idempotent() {
    let tmp = fixture();
    let first = migrate_guids(&tmp.0).unwrap();
    assert!(first
        .updated
        .iter()
        .any(|p| p.ends_with("scene_00.scene.json")));
    assert!(first.unresolved.iter().any(|p| p.contains("gone.png")));
    let scene = fs::read_to_string(tmp.0.join("assets/scene_00.scene.json")).unwrap();
    let mesh_id = AssetId::deterministic_from_path("assets/mesh_00.gltf").to_string();
    assert!(scene.contains(&mesh_id));
    assert!(scene.contains("assets/mesh_00.gltf"));
    let broken = fs::read_to_string(tmp.0.join("assets/scene_01.scene.json")).unwrap();
    assert!(broken.contains("assets/gone.png"));
    assert_eq!(broken.matches("\"guid\"").count(), 2);
    let snap = snapshot(&tmp.0);
    let second = migrate_guids(&tmp.0).unwrap();
    assert!(second.updated.is_empty());
    assert_eq!(snapshot(&tmp.0), snap);
}

#[test]
fn move_rewrites_refs_and_rolls_back() {
    let tmp = fixture();
    let before = snapshot(&tmp.0);
    let src = Path::new("assets/tex_00.png");
    let dst = Path::new("assets/moved/tex_00.png");
    let plan = plan_move(&tmp.0, src, dst).unwrap();
    let rewrite_paths: Vec<&str> = plan
        .edits
        .iter()
        .filter(|e| e.op == "rewrite")
        .map(|e| e.path.as_str())
        .collect();
    assert!(rewrite_paths.contains(&"assets/mat_00.mat.json"));
    assert!(rewrite_paths.contains(&"assets/mesh_00.gltf"));
    assert!(rewrite_paths.contains(&"assets/scene_00.scene.json"));
    assert!(plan
        .edits
        .iter()
        .any(|e| e.op == "rename" && e.path == "assets/tex_00.png"));
    assert!(plan
        .edits
        .iter()
        .any(|e| e.op == "rename" && e.path == "assets/tex_00.png.aether.meta"));

    let dry = apply_move(
        &tmp.0,
        src,
        dst,
        &ApplyOptions {
            dry_run: true,
            fail_before_step: None,
        },
    )
    .unwrap();
    assert!(dry.dry_run);
    assert_eq!(snapshot(&tmp.0), before);

    let err = apply_move(
        &tmp.0,
        src,
        dst,
        &ApplyOptions {
            dry_run: false,
            fail_before_step: Some(1),
        },
    )
    .unwrap_err();
    assert!(err.contains("AE-REF-0006"), "{err}");
    assert!(err.contains("rolled back"), "{err}");
    assert_eq!(snapshot(&tmp.0), before);

    apply_move(
        &tmp.0,
        src,
        dst,
        &ApplyOptions {
            dry_run: false,
            fail_before_step: None,
        },
    )
    .unwrap();
    let id = AssetId::deterministic_from_path("assets/tex_00.png");
    let graph = load(&tmp.0).unwrap();
    let moved = graph.get(&id).unwrap();
    assert_eq!(moved.path, "assets/moved/tex_00.png");
    assert!(graph.lookup("assets/tex_00.png").is_none());
    assert_eq!(
        paths_of(&graph, &graph.dependents(&id)),
        vec![
            "assets/mat_00.mat.json".to_string(),
            "assets/mesh_00.gltf".to_string(),
            "assets/scene_00.scene.json".to_string(),
        ]
    );
    let mat = fs::read_to_string(tmp.0.join("assets/mat_00.mat.json")).unwrap();
    assert!(mat.contains("assets/moved/tex_00.png"));
    assert!(mat.contains("assets/tex_01.png"));
    assert!(!mat.contains("assets/tex_00.png"));
    let gltf = fs::read_to_string(tmp.0.join("assets/mesh_00.gltf")).unwrap();
    assert!(gltf.contains("moved/tex_00.png"));
    assert!(!gltf.contains("\"tex_00.png\""));
    let meta = fs::read_to_string(tmp.0.join("assets/moved/tex_00.png.aether.meta")).unwrap();
    assert!(meta.contains(&id.to_string()));
    assert!(!tmp.0.join("assets/tex_00.png").exists());
    assert!(!tmp.0.join("assets/tex_00.png.aether.meta").exists());
}

#[test]
fn duplicate_uuid_keeps_the_first_sidecar() {
    let tmp = Tmp::new("dup");
    let id = AssetId::deterministic_from_path("shared");
    for name in ["a.glb", "b.glb"] {
        let path = tmp.0.join(name);
        fs::write(&path, b"x").unwrap();
        let meta = format!(
            "{{\n  \"schema_version\": 1,\n  \"asset_id\": \"{id}\",\n  \"kind\": \"mesh\",\n  \"source_hash\": \"0123456789abcdef\"\n}}\n"
        );
        let mut side = path.into_os_string();
        side.push(".aether.meta");
        fs::write(side, meta).unwrap();
    }
    let graph = load(&tmp.0).unwrap();
    assert_eq!(graph.assets().len(), 1);
    assert_eq!(graph.assets()[0].path, "a.glb");
    assert!(graph
        .report()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-REF-0004"));
}

#[test]
fn mtl_refs_come_from_validate() {
    let tmp = Tmp::new("mtl");
    write_asset(
        &tmp.0,
        "textures/oak.ppm",
        "texture",
        "P3\n1 1\n255\n1 2 3\n",
    );
    write_asset(
        &tmp.0,
        "materials/wood.mtl",
        "material",
        "newmtl Wood\nmap_Kd ../textures/oak.ppm\n",
    );
    let graph = load(&tmp.0).unwrap();
    let wood = graph.lookup("materials/wood.mtl").unwrap();
    assert_eq!(
        paths_of(&graph, &graph.dependencies(&wood)),
        vec!["textures/oak.ppm".to_string()]
    );
}

#[test]
fn cli_json_schema_and_exit_codes() {
    let tmp = fixture();
    let root = tmp.0.display().to_string();
    let missing = run(&args(&["missing", &root, "--json"]));
    assert_eq!(missing.code, 1);
    assert!(missing.stdout.contains("aether.assetgraph.v1"));
    assert!(missing.stdout.contains("aether.diag.v1"));
    assert!(missing.stdout.contains("AE-REF-0001"));

    let who = run(&args(&["--json", "who-uses", &root, "assets/tex_00.png"]));
    assert_eq!(who.code, 0);
    assert!(who.stdout.contains("assets/mat_00.mat.json"));

    let orphans = run(&args(&["orphans", &root, "--json"]));
    assert_eq!(orphans.code, 0);
    assert!(orphans.stdout.contains("assets/tex_07.png"));

    let bad = run(&args(&["nope"]));
    assert_eq!(bad.code, 2);

    let dry = run(&args(&[
        "move",
        &root,
        "assets/tex_07.png",
        "assets/kept/tex_07.png",
        "--dry-run",
        "--json",
    ]));
    assert_eq!(dry.code, 0);
    assert!(tmp.0.join("assets/tex_07.png").is_file());
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}
