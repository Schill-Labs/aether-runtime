//! The editor viewport against the shipped game: the same scene is drawn through Studio's shipped
//! view and through the player from an exported `.apak`, and the two images are compared.

use aether_core::world_doc::{
    CameraDef, EntityId, MaterialEdgeDef, MaterialNodeDef, MeshRef, UnifiedScene,
};
use aether_host::editor::EditorState;
use aether_host::project_porter::encode_png_rgba8;
use aether_host::{content, shipped, UnifiedBridge};
use aether_player::pak_loader::load_pak_from_path;
use aether_player::scene_runtime::RuntimeState;
use aether_render::{preferred_instance_descriptor, PlatformTarget, RenderCameraDef, Renderer};
use aether_studio::shipped_view::ShippedView;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;
const FRAMES: u32 = 8;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_renderer() -> Option<Renderer> {
    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::PRIMARY));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    // The call the player makes.
    Some(
        pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            WIDTH, HEIGHT, &adapter, false,
        ))
        .expect("an adapter exists but the renderer did not open on it"),
    )
}

fn image(renderer: &mut Renderer) -> Vec<u8> {
    for _ in 0..FRAMES {
        renderer.frame();
    }
    pollster::block_on(renderer.capture_rgba()).expect("capture")
}

struct Difference {
    mean: f64,
    /// Fraction of pixels with a channel more than 8 steps apart.
    changed: f64,
}

fn difference(a: &[u8], b: &[u8]) -> Difference {
    assert_eq!(a.len(), b.len());
    let mut sum = 0u64;
    let mut changed = 0u64;
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let mut worst = 0;
        for c in 0..3 {
            let d = x[c].abs_diff(y[c]);
            sum += u64::from(d);
            worst = worst.max(d);
        }
        changed += u64::from(worst > 8);
    }
    let pixels = (a.len() / 4) as f64;
    Difference {
        mean: sum as f64 / (pixels * 3.0),
        changed: changed as f64 / pixels,
    }
}

fn add(
    scene: &mut UnifiedScene,
    name: &str,
    mesh: &str,
    at: [f32; 3],
    scale: [f32; 3],
    color: [f32; 4],
) -> EntityId {
    let material = scene.alloc_material(name);
    if let Some(m) = scene.materials.get_mut(&material) {
        m.base_color = color;
        m.roughness = 0.4;
    }
    let id = scene.spawn(name);
    let e = scene.entities.get_mut(&id).unwrap();
    e.transform.translation = at;
    e.transform.scale = scale;
    e.mesh = Some(MeshRef {
        asset_path: mesh.to_string(),
        ..Default::default()
    });
    e.material = Some(material);
    id
}

/// An imported textured model, a plain material, a metal one and a node-graph one.
fn level(dir: &Path) -> (UnifiedBridge, EntityId) {
    let mut bridge = UnifiedBridge::new(BTreeMap::new());
    bridge.scene = UnifiedScene::new("ShippedView");
    bridge.content.open(&dir.join("project")).unwrap();
    let source = dir.join("Lantern.glb");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb"),
        &source,
    )
    .unwrap();
    let mut library = std::mem::take(&mut bridge.content);
    let entry = library.import_now(&mut bridge, &source).unwrap();
    bridge.content = library;
    content::place(
        &mut bridge.editor,
        &mut bridge.scene,
        &entry,
        [0.0, 0.0, 0.0],
        0.12,
    )
    .unwrap();

    let scene = &mut bridge.scene;
    add(
        scene,
        "floor",
        "primitive:cube",
        [0.0, -0.1, 0.0],
        [9.0, 0.2, 9.0],
        [0.5, 0.5, 0.52, 1.0],
    );
    let orb = add(
        scene,
        "orb",
        "primitive:orb",
        [-2.0, 0.8, 0.0],
        [1.0; 3],
        [0.9, 0.12, 0.08, 1.0],
    );
    let metal = scene.entities[&orb].material.unwrap();
    scene.materials.get_mut(&metal).unwrap().metallic = 0.9;
    let graphed = add(
        scene,
        "graphed",
        "primitive:cube",
        [2.0, 0.6, 0.0],
        [1.0; 3],
        [0.8; 4],
    );
    let material = scene.entities[&graphed].material.unwrap();
    let graph = scene.materials.get_mut(&material).unwrap();
    graph.graph_nodes = vec![
        MaterialNodeDef {
            id: 1,
            kind: "ConstVec3".to_string(),
            params: BTreeMap::from([("x".into(), 0.02), ("y".into(), 0.6), ("z".into(), 0.05)]),
        },
        MaterialNodeDef {
            id: 2,
            kind: "MaterialOutput".to_string(),
            params: BTreeMap::new(),
        },
    ];
    graph.graph_edges = vec![MaterialEdgeDef {
        from_node: 1,
        from_slot: "value".to_string(),
        to_node: 2,
        to_slot: "base_color".to_string(),
    }];

    let camera = scene.spawn("camera");
    let e = scene.entities.get_mut(&camera).unwrap();
    e.transform.translation = [0.0, 1.6, 7.0];
    e.camera = Some(CameraDef::default());
    scene.active_camera = Some(camera);
    scene.propagate_transforms();
    (bridge, orb)
}

/// Export the scene and let the player draw it from the file.
fn player_image(bridge: &UnifiedBridge, out: &Path) -> (Vec<u8>, RenderCameraDef) {
    let assets = shipped::collect(bridge);
    assert!(assets.missing.is_empty(), "missing: {:?}", assets.missing);
    EditorState::new()
        .cook_shipped_scene(out, &assets, None, PlatformTarget::PcDx12Ultra)
        .unwrap();
    let pak = load_pak_from_path(&out.join("game.apak"), None).unwrap();

    // The art is in the file: imported geometry, not a box of its bounds, and its textures.
    for mesh in &assets.meshes {
        let packed = pak
            .meshes
            .iter()
            .find(|m| m.name == mesh.name)
            .unwrap_or_else(|| panic!("{} is not in the pak", mesh.name));
        assert_eq!(packed.vertices.len(), mesh.positions.len(), "{}", mesh.name);
        assert_eq!(packed.indices, mesh.indices, "{}", mesh.name);
    }
    assert!(
        pak.meshes
            .iter()
            .any(|m| m.name.starts_with(content::KEY_PREFIX) && m.vertices.len() > 500),
        "the imported model shipped without its geometry"
    );
    assert_eq!(pak.textures.len(), assets.textures.len());
    assert!(pak.textures.len() >= 3 + 4, "imported textures are missing");

    let mut renderer = open_renderer().expect("adapter vanished");
    let mut runtime = RuntimeState::from_loaded_pak(Some(&pak));
    let camera = runtime.current_camera();
    runtime.upload_static_resources(&mut renderer, Some(&pak));
    runtime.sync_to_renderer(&mut renderer);
    (image(&mut renderer), camera)
}

fn compare_viewport_with_player() {
    if open_renderer().is_none() {
        println!("SKIPPED: no GPU adapter");
        return;
    }
    let dir = Temp(std::env::temp_dir().join(format!("aether_shipped_{}", std::process::id())));
    let _ = fs::remove_dir_all(&dir.0);
    fs::create_dir_all(&dir.0).unwrap();
    let (mut bridge, orb) = level(&dir.0);

    let (player, camera) = player_image(&bridge, &dir.0.join("first"));
    let colors: std::collections::BTreeSet<&[u8; 4]> = player.as_chunks::<4>().0.iter().collect();
    assert!(colors.len() > 500, "the player drew almost nothing");
    let green = player
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            i32::from(p[1]) > i32::from(p[0]) + 25 && i32::from(p[1]) > i32::from(p[2]) + 25
        })
        .count();
    assert!(
        green > 200,
        "the node-graph material did not draw: {green} green pixels"
    );

    let mut editor_renderer = open_renderer().expect("adapter vanished");
    let mut view = ShippedView::new();
    view.sync(&bridge, &mut editor_renderer, camera).unwrap();
    let editor = image(&mut editor_renderer);
    let same = difference(&editor, &player);
    println!(
        "viewport vs player: mean {:.4}, changed {:.4}",
        same.mean, same.changed
    );
    assert!(
        same.mean < 1.0 && same.changed < 0.005,
        "viewport differs from the game: mean {:.3}, changed {:.4}",
        same.mean,
        same.changed
    );

    // Edit through the editor, without reopening anything. The viewport must follow, and again
    // match a fresh export.
    let material = bridge.scene.entities[&orb].material.unwrap();
    bridge
        .scene
        .materials
        .get_mut(&material)
        .unwrap()
        .base_color = [0.05, 0.15, 0.95, 1.0];
    bridge
        .scene
        .entities
        .get_mut(&orb)
        .unwrap()
        .transform
        .translation = [-2.4, 2.0, 0.0];
    bridge.scene.propagate_transforms();
    view.mark_dirty();
    let done = view.sync(&bridge, &mut editor_renderer, camera).unwrap();
    assert!(done.synced_scene && !done.rebuilt_assets);
    let edited = image(&mut editor_renderer);
    let moved = difference(&edited, &player);
    assert!(
        moved.changed > 0.02,
        "the viewport did not follow the edit: changed {:.4}",
        moved.changed
    );
    let (player_edited, _) = player_image(&bridge, &dir.0.join("second"));
    let same = difference(&edited, &player_edited);
    println!(
        "after edit: mean {:.4}, changed {:.4}",
        same.mean, same.changed
    );
    assert!(
        same.mean < 1.5 && same.changed < 0.01,
        "edited viewport differs from the game: mean {:.3}, changed {:.4}",
        same.mean,
        same.changed
    );

    if let Some(out) = std::env::var_os("AETHER_EVIDENCE_DIR") {
        let out = PathBuf::from(out);
        fs::create_dir_all(&out).unwrap();
        for (name, rgba) in [
            ("editor_viewport", &edited),
            ("player_from_apak", &player_edited),
        ] {
            let png = encode_png_rgba8(rgba, WIDTH, HEIGHT).unwrap();
            fs::write(out.join(format!("{name}.png")), png).unwrap();
        }
    }
}

/// Catches: the viewport using other renderer settings than the player, the exported pak losing
/// imported geometry or textures, and edits not reaching the shipped view.
#[test]
fn editor_viewport_matches_the_player() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(compare_viewport_with_player)
        .unwrap()
        .join()
        .unwrap();
}
