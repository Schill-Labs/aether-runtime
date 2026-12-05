//! Content pipeline behaviour: import, thumbnails, placement, reopen, reimport, background jobs.

use aether_core::world_doc::UnifiedScene;
use aether_host::content::{self, ContentKind, ContentLibrary, ImportQueue};
use aether_host::UnifiedBridge;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("aether_content_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(dir: &Path) -> UnifiedBridge {
    let mut bridge = UnifiedBridge::new(BTreeMap::new());
    bridge.content.open(&dir.join("project")).unwrap();
    bridge
}

fn import(bridge: &mut UnifiedBridge, source: &Path) -> content::ContentEntry {
    let mut lib = std::mem::take(&mut bridge.content);
    let result = lib.import_now(bridge, source);
    bridge.content = lib;
    result.unwrap_or_else(|e| panic!("{}: {e}", source.display()))
}

fn repo_asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio")
        .join(name)
}

fn distinct_colors(img: &aether_host::asset_import::DecodedImage) -> usize {
    img.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// Catches: imported textures or parts not reaching the caches, blank thumbnails, placement that
/// is not one undo step, and assets lost when the scene is reopened.
#[test]
fn gltf_import_place_save_and_reopen() {
    let tmp = Temp::new("gltf");
    let source = tmp.0.join("Lantern.glb");
    fs::copy(repo_asset("Lantern.glb"), &source).unwrap();
    let mut bridge = project(&tmp.0);
    let entry = import(&mut bridge, &source);
    assert_eq!(entry.kind, ContentKind::Mesh);
    assert_eq!(entry.parts.len(), 3);
    assert_eq!(entry.images, 4);
    assert!(entry.parts[0].textures.contains_key("base_color"));
    for part in &entry.parts {
        for key in part.textures.values() {
            assert!(
                bridge.cached_texture(key).is_some(),
                "texture {key} not uploaded"
            );
        }
    }
    let thumb = bridge.content.thumbnail(&entry.id).unwrap();
    assert_eq!((thumb.width, thumb.height), (128, 128));
    assert!(distinct_colors(&thumb) > 40, "thumbnail looks blank");

    let before = bridge.scene.len();
    let top = content::place(
        &mut bridge.editor,
        &mut bridge.scene,
        &entry,
        [1.0, 0.0, -2.0],
        0.1,
    )
    .unwrap();
    assert_eq!(bridge.scene.len(), before + 4, "group plus three parts");
    assert_eq!(bridge.editor.selection, vec![top]);
    let materials = bridge.scene.materials.len();
    content::place(
        &mut bridge.editor,
        &mut bridge.scene,
        &entry,
        [4.0, 0.0, 0.0],
        0.1,
    )
    .unwrap();
    assert_eq!(
        bridge.scene.materials.len(),
        materials,
        "placements must share materials"
    );
    assert!(bridge.editor.undo(&mut bridge.scene));
    assert!(bridge.editor.undo(&mut bridge.scene));
    assert_eq!(bridge.scene.len(), before);
    assert!(bridge.editor.redo(&mut bridge.scene));
    assert_eq!(bridge.scene.len(), before + 4);

    let scene_path = tmp.0.join("project").join("Scenes").join("a.aether");
    bridge.save_aether_file(&scene_path).unwrap();
    fs::remove_file(&source).unwrap();

    let mut fresh = UnifiedBridge::new(BTreeMap::new());
    fresh.scene =
        UnifiedScene::from_aether_text(&fs::read_to_string(&scene_path).unwrap()).unwrap();
    let missing = fresh.load_scene_content(&scene_path);
    assert!(missing.is_empty(), "{missing:?}");
    for part in 0..3 {
        assert!(fresh.has_mesh_asset(&content::mesh_key(&entry.id, part)));
    }
    let key = &entry.parts[0].textures["base_color"];
    assert_eq!(
        fresh.cached_texture(key).unwrap().rgba,
        bridge.cached_texture(key).unwrap().rgba
    );
}

/// Catches: reimport not detected or not applied, and a broken source destroying good content.
#[test]
fn reimport_follows_the_source_and_survives_a_broken_file() {
    let tmp = Temp::new("reimport");
    let source = tmp.0.join("grid.glb");
    content::write_test_glb(&source, 8, 64).unwrap();
    let mut bridge = project(&tmp.0);
    let first = import(&mut bridge, &source);
    assert_eq!(first.triangles, 128);
    assert!(bridge.content.stale().is_empty());

    content::write_test_glb(&source, 16, 64).unwrap();
    assert_eq!(bridge.content.stale(), vec![first.id.clone()]);
    let second = import(&mut bridge, &source);
    assert_eq!(second.id, first.id);
    assert_eq!(second.revision, 2);
    assert_eq!(second.triangles, 512);
    assert!(bridge.content.stale().is_empty());

    fs::write(&source, b"not a model").unwrap();
    let mut lib = std::mem::take(&mut bridge.content);
    assert!(lib.import_now(&mut bridge, &source).is_err());
    bridge.content = lib;
    assert_eq!(bridge.content.get(&first.id).unwrap().triangles, 512);
    let kept = tmp.0.join("project/Content").join(&first.id);
    assert_eq!(
        aether_host::asset_import::import_asset(&kept, &Default::default())
            .unwrap()
            .total_triangles,
        512,
        "the good copy was overwritten"
    );
}

/// Catches: side files of OBJ and glTF left behind, and references that escape the asset folder
/// being copied.
#[test]
fn side_files_travel_with_the_asset() {
    let tmp = Temp::new("deps");
    let src = tmp.0.join("src");
    fs::create_dir_all(src.join("tex")).unwrap();
    fs::write(tmp.0.join("secret.txt"), "private").unwrap();
    aether_host::write_rgba8_png(&src.join("tex/wood.png"), 4, 4, &[200u8; 64]).unwrap();
    fs::write(
        src.join("box.mtl"),
        "newmtl W\nKd 1 1 1\nmap_Kd tex/wood.png\n",
    )
    .unwrap();
    let body = "usemtl W\nv -1 0 -1\nv 1 0 -1\nv 1 0 1\nvt 0 0\nvt 1 0\nvt 1 1\nf 1/1 2/2 3/3\n";
    fs::write(
        src.join("evil.obj"),
        format!("mtllib ../secret.txt\n{body}"),
    )
    .unwrap();
    fs::write(src.join("box.obj"), format!("mtllib box.mtl\n{body}")).unwrap();
    let mut bridge = project(&tmp.0);
    let mut lib = std::mem::take(&mut bridge.content);
    assert!(lib.import_now(&mut bridge, &src.join("evil.obj")).is_err());
    bridge.content = lib;
    assert!(!tmp.0.join("project/Content/secret.txt").exists());
    assert!(!tmp.0.join("project/secret.txt").exists());
    import(&mut bridge, &src.join("box.obj"));
    let folder = tmp.0.join("project/Content/box");
    assert!(folder.join("box.mtl").is_file());
    assert!(folder.join("tex/wood.png").is_file());
    assert!(!tmp.0.join("project/Content/.staging").exists());

    fs::write(
        src.join("quad.fbx"),
        "; FBX 7.4.0 project file\nObjects: {\n  Geometry: 100, \"Geometry::Quad\", \"Mesh\" {\n    Vertices: *12 { a: -1,0,-1, 1,0,-1, 1,0,1, -1,0,1 }\n    PolygonVertexIndex: *4 { a: 0, 1, 2, -4 }\n  }\n}\n",
    )
    .unwrap();
    assert_eq!(import(&mut bridge, &src.join("quad.fbx")).triangles, 2);
    assert_eq!(bridge.content.search("quad mesh", None).len(), 1);
    assert_eq!(bridge.content.search("", Some(ContentKind::Mesh)).len(), 2);
    assert!(bridge.content.search("lantern", None).is_empty());
}

/// Catches: HDR range being clipped on environment import, textures not assignable, and the
/// choice not surviving save and reload.
#[test]
fn textures_and_environments() {
    let tmp = Temp::new("env");
    let png = tmp.0.join("paint.png");
    aether_host::write_rgba8_png(&png, 8, 8, &[10u8, 200, 30, 255].repeat(64)).unwrap();
    let exr = tmp.0.join("sky.exr");
    image::Rgb32FImage::from_pixel(16, 8, image::Rgb([4.0, 2.0, 0.5]))
        .save(&exr)
        .unwrap();
    let mut bridge = project(&tmp.0);
    let paint = import(&mut bridge, &png);
    let sky = import(&mut bridge, &exr);
    let hdr = import(&mut bridge, &repo_asset("studio_small_08_2k.hdr"));
    assert_eq!(sky.kind, ContentKind::Environment);
    let env = bridge.content.environment(&sky.id).unwrap();
    assert!(
        (env.rgb[0] - 4.0).abs() < 1e-3,
        "EXR range lost: {}",
        env.rgb[0]
    );
    let studio = bridge.content.environment(&hdr.id).unwrap();
    assert!(
        studio.rgb.iter().copied().fold(0.0f32, f32::max) > 1.5,
        "HDR clipped"
    );

    bridge
        .editor
        .execute(
            &mut bridge.scene,
            "spawn",
            &serde_json::json!({"kind": "cube"}),
        )
        .unwrap();
    let cube = bridge.editor.primary().unwrap();
    let material = bridge.scene.get(cube).unwrap().material.unwrap();
    content::assign_texture(
        &mut bridge.editor,
        &mut bridge.scene,
        material,
        "base_color",
        Some(&paint),
    )
    .unwrap();
    let key = bridge.scene.materials[&material].textures["base_color"].clone();
    assert_eq!(
        &bridge.cached_texture(&key).unwrap().rgba[..4],
        &[10, 200, 30, 255]
    );
    assert!(content::set_environment(&mut bridge.editor, &mut bridge.scene, Some(&paint)).is_err());
    content::set_environment(&mut bridge.editor, &mut bridge.scene, Some(&sky)).unwrap();
    let reloaded = UnifiedScene::from_aether_text(&bridge.scene.to_aether_text()).unwrap();
    assert_eq!(content::environment_of(&reloaded), Some(sky.id.clone()));
    assert!(ContentLibrary::referenced_ids(&reloaded).contains(&paint.id));
}

/// Catches: imports running on the calling thread, lost jobs and unreported failures.
#[test]
fn background_queue_reports_progress_and_failures() {
    let tmp = Temp::new("queue");
    let good = tmp.0.join("big.glb");
    content::write_test_glb(&good, 300, 1024).unwrap();
    let bad = tmp.0.join("bad.glb");
    fs::write(&bad, b"nope").unwrap();
    let mut bridge = project(&tmp.0);
    let mut queue = ImportQueue::default();
    let direct = std::time::Instant::now();
    let a = bridge.content.plan(&good).unwrap();
    assert!(
        bridge.content.plan(&good).is_err(),
        "the same file was queued twice"
    );
    let id_a = queue.submit(a);
    let id_b = queue.submit(bridge.content.plan(&bad).unwrap());
    let submit_time = direct.elapsed();
    assert_eq!(queue.pending(), 2);
    assert!(queue.status().iter().any(|s| s.job == id_a));
    let mut done = Vec::new();
    let started = std::time::Instant::now();
    while queue.pending() > 0 {
        done.extend(queue.poll());
        assert!(started.elapsed().as_secs() < 300, "import never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        submit_time < started.elapsed(),
        "submit blocked for the whole import"
    );
    assert_eq!(done.len(), 2);
    for f in done {
        if f.job == id_b {
            assert!(f.result.is_err());
            bridge.content.release(&f.id);
        } else {
            let mut lib = std::mem::take(&mut bridge.content);
            lib.commit(&mut bridge, f.result.unwrap()).unwrap();
            bridge.content = lib;
        }
    }
    assert_eq!(bridge.content.len(), 1);
}

/// Catches: an asset placed after reopening a project (when no scene refers to it yet) drawing
/// as nothing because its geometry was never loaded.
#[test]
fn placing_after_reopening_a_project_loads_the_asset() {
    let tmp = Temp::new("lazy");
    let source = tmp.0.join("grid.glb");
    content::write_test_glb(&source, 8, 64).unwrap();
    let id = {
        let mut bridge = project(&tmp.0);
        import(&mut bridge, &source).id
    };
    let mut fresh = project(&tmp.0);
    let key = content::mesh_key(&id, 0);
    assert!(!fresh.has_mesh_asset(&key), "nothing refers to it yet");
    let mut renderer = aether_render::Renderer::stub(64, 64);
    aether_host::editor_commands::execute(
        &mut fresh,
        &mut renderer,
        "asset_place",
        &serde_json::json!({"asset": id}),
    )
    .unwrap();
    assert!(fresh.has_mesh_asset(&key));
}

/// Catches: a second project reusing an asset id and being shown the first project's geometry
/// from the shared caches.
#[test]
fn switching_projects_reloads_assets_with_the_same_id() {
    let tmp = Temp::new("switch");
    let make = |dir: &str, side: u32| {
        let source = tmp.0.join(dir).join("shape.obj");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        let text = [
            "v 0 0 0".into(),
            format!("v {side} 0 0"),
            format!("v 0 {side} 0"),
            "f 1 2 3".into(),
        ];
        fs::write(&source, text.join("\n")).unwrap();
        source
    };
    let (one, two) = (make("a", 1), make("b", 5));
    let mut bridge = UnifiedBridge::new(BTreeMap::new());
    bridge.content.open(&tmp.0.join("project_two")).unwrap();
    let id = import(&mut bridge, &two).id;
    bridge.content.open(&tmp.0.join("project_one")).unwrap();
    assert_eq!(import(&mut bridge, &one).id, id, "test needs a shared id");
    let widest = |bridge: &UnifiedBridge| {
        let mesh = bridge.mesh_asset(&content::mesh_key(&id, 0)).unwrap();
        mesh.vertices
            .iter()
            .map(|v| v.position[0])
            .fold(f32::MIN, f32::max)
            - mesh
                .vertices
                .iter()
                .map(|v| v.position[0])
                .fold(f32::MAX, f32::min)
    };
    let narrow = widest(&bridge);
    bridge.content.open(&tmp.0.join("project_two")).unwrap();
    let mut lib = std::mem::take(&mut bridge.content);
    lib.ensure_loaded(&mut bridge, &id).unwrap();
    bridge.content = lib;
    assert!(
        widest(&bridge) > narrow * 3.0,
        "stale geometry from the other project"
    );
}

/// Catches: reopening the same project while an import runs handing its id out twice, and a
/// texture name with spaces being left behind.
#[test]
fn reservations_survive_reopening_and_spaced_texture_names_are_copied() {
    let tmp = Temp::new("reserve");
    let source = tmp.0.join("box.obj");
    let obj = [
        "mtllib box.mtl",
        "usemtl m",
        "v 0 0 0",
        "v 1 0 0",
        "v 0 1 0",
        "f 1 2 3",
    ];
    fs::write(&source, obj.join("\n")).unwrap();
    fs::write(
        tmp.0.join("box.mtl"),
        ["newmtl m", "map_Kd old wood.png"].join("\n"),
    )
    .unwrap();
    fs::write(tmp.0.join("old wood.png"), b"x").unwrap();
    assert!(content::referenced_files(&source).contains(&"old wood.png".to_string()));
    let mut bridge = project(&tmp.0);
    let first = bridge.content.plan(&source).unwrap();
    bridge.content.open(&tmp.0.join("project")).unwrap();
    assert!(
        bridge.content.plan(&source).is_err(),
        "{} was handed out twice",
        first.id
    );
}

/// Catches: a hand-edited or hostile library index steering file access outside `Content/`.
#[test]
fn a_library_with_an_escaping_id_is_refused() {
    let tmp = Temp::new("bad_id");
    let content = tmp.0.join("project").join("Content");
    fs::create_dir_all(&content).unwrap();
    let source = tmp.0.join("Lantern.glb");
    fs::copy(repo_asset("Lantern.glb"), &source).unwrap();
    let mut bridge = project(&tmp.0);
    import(&mut bridge, &source);
    let index = content.join("library.json");
    let good = fs::read_to_string(&index).unwrap();
    for (field, bad) in [
        ("id", "../outside"),
        ("id", "a/../../b"),
        ("id", "/etc/passwd"),
        ("id", "C:/x"),
        ("thumbnail", "../../secret.png"),
    ] {
        let mut value: serde_json::Value = serde_json::from_str(&good).unwrap();
        value["entries"][0][field] = bad.into();
        fs::write(&index, value.to_string()).unwrap();
        let err = ContentLibrary::default()
            .open(&tmp.0.join("project"))
            .expect_err(bad);
        assert!(err.contains("unsafe"), "{err}");
    }
    fs::write(&index, good).unwrap();
    ContentLibrary::default()
        .open(&tmp.0.join("project"))
        .unwrap();
}
