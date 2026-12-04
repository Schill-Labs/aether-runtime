//! Phase 4 Authoring Benchmark (`greybox_csg`, `atlas_pack`, `ptex_import`, `save_slot`).

use aether_core::world_doc::UnifiedScene;
use aether_core::{
    build_greybox_mesh, export_greybox_glb, load_save_slot_verified, merge_greybox_meshes,
    register_greybox_in_parry, write_save_slot_atomic, DoorwayCut, GreyboxBrush, GreyboxShape,
    InputProfile, ParryPhysicsWorld, SaveGamePayload, WallSide,
};
use aether_host::ptex_import::parse_ptex_str;
use aether_render::{pack_rgba_atlas, AtlasPackConfig, AtlasSpriteInput};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn main() {
    // 1. Greybox CSG multi-room + stairs + arch + spline -> GLB + parry3d raycasts
    let brushes = [
        GreyboxBrush {
            id: "hall".to_string(),
            shape: GreyboxShape::RoomShell {
                width: 14.0,
                height: 4.5,
                depth: 12.0,
                wall_thickness: 0.35,
                doorways: vec![
                    DoorwayCut {
                        wall: WallSide::South,
                        offset: 0.0,
                        width: 2.2,
                        height: 2.6,
                    },
                    DoorwayCut {
                        wall: WallSide::North,
                        offset: -2.0,
                        width: 2.0,
                        height: 2.5,
                    },
                ],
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
                steps: 14,
                width: 3.0,
                height: 3.5,
                depth: 4.5,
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
                span: 3.2,
                height: 4.0,
                thickness: 0.45,
                depth: 0.6,
                segments: 16,
            },
            position: [0.0, 0.0, 6.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.25,
            uv_scale: 0.5,
            material: "greybox_grid".to_string(),
        },
        GreyboxBrush {
            id: "walkway".to_string(),
            shape: GreyboxShape::SplineExtrude {
                points: vec![[0.0, 0.0, 6.0], [0.0, 0.0, 12.0], [4.0, 0.5, 16.0]],
                width: 2.2,
                height: 0.3,
            },
            position: [0.0, 0.0, 0.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.25,
            uv_scale: 0.5,
            material: "greybox_grid".to_string(),
        },
    ];

    let t_gb = Instant::now();
    let meshes: Vec<_> = brushes
        .iter()
        .map(|b| build_greybox_mesh(b).expect("build greybox"))
        .collect();
    let merged = merge_greybox_meshes(&meshes);
    let greybox_mesh_ms = t_gb.elapsed().as_secs_f64() * 1000.0;

    let t_glb = Instant::now();
    let glb = export_greybox_glb("Phase4BenchLevel", &merged).expect("export glb");
    let glb_export_ms = t_glb.elapsed().as_secs_f64() * 1000.0;

    let mut parry_world = ParryPhysicsWorld::default();
    let parry_tris = register_greybox_in_parry(&mut parry_world, &merged).expect("parry reg");
    let t_ray = Instant::now();
    let mut hits = 0usize;
    for _ in 0..1000 {
        if parry_world
            .raycast([4.0, 1.5, 0.0], [0.0, 0.0, 1.0], 20.0)
            .expect("raycast")
            .is_some()
        {
            hits += 1;
        }
    }
    let parry_ray_us = (t_ray.elapsed().as_secs_f64() * 1_000_000.0) / 1000.0;

    // 2. MaxRects 64-sprite RGBA8 atlas packing
    let sprites: Vec<AtlasSpriteInput> = (0..64u32)
        .map(|i| {
            let w = 24 + (i * 11) % 72;
            let h = 24 + (i * 19) % 72;
            let rgba = vec![((i * 17) % 255) as u8; (w * h * 4) as usize];
            AtlasSpriteInput {
                name: format!("hud_icon_{i:02}"),
                width: w,
                height: h,
                rgba,
            }
        })
        .collect();
    let t_atlas = Instant::now();
    let packed = pack_rgba_atlas(&sprites, AtlasPackConfig::default()).expect("pack atlas");
    let atlas_ms = t_atlas.elapsed().as_secs_f64() * 1000.0;
    let sprites_per_sec = 64.0 / (atlas_ms / 1000.0).max(1e-6);

    // 3. Material Maker .ptex graph parse
    let sample_ptex = r#"{
        "name": "weathered_steel",
        "nodes": [
            {"name": "fbm", "type": "fbm2", "parameters": {"scale_x": 6.0, "scale_y": 6.0}},
            {"name": "tones", "type": "tones_step", "parameters": {"value": 0.45}},
            {"name": "Material", "type": "material", "parameters": {
                "albedo_color": {"r": 0.55, "g": 0.58, "b": 0.62, "a": 1.0},
                "metallic": 0.88, "roughness": 0.34, "normal_strength": 1.1
            }}
        ],
        "connections": [
            {"from": "fbm", "from_port": 0, "to": "tones", "to_port": 0},
            {"from": "tones", "from_port": 0, "to": "Material", "to_port": 2}
        ]
    }"#;
    let t_ptex = Instant::now();
    for _ in 0..100 {
        let _ = parse_ptex_str("weathered_steel", sample_ptex).expect("parse ptex");
    }
    let ptex_parse_us = (t_ptex.elapsed().as_secs_f64() * 1_000_000.0) / 100.0;

    // 4. Atomic SHA-256 save-slot write + verified load
    let tmp_dir = std::env::temp_dir().join(format!(
        "aether_p4_bench_save_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let mut scene = UnifiedScene::new("Phase4BenchWorld");
    for i in 0..32 {
        scene.spawn(format!("prop_{i:02}"));
    }
    let payload = SaveGamePayload {
        scene,
        input_profile: InputProfile::default(),
        custom_data: BTreeMap::new(),
    };
    let t_sw = Instant::now();
    let (save_path, _) = write_save_slot_atomic(
        &tmp_dir,
        "bench_slot",
        "Bench Slot",
        42.0,
        "bench_hash",
        payload,
    )
    .expect("write save");
    let save_write_ms = t_sw.elapsed().as_secs_f64() * 1000.0;
    let save_bytes = std::fs::metadata(&save_path).map(|m| m.len()).unwrap_or(0);

    let t_sl = Instant::now();
    let loaded = load_save_slot_verified(&tmp_dir, "bench_slot").expect("load save");
    let save_load_ms = t_sl.elapsed().as_secs_f64() * 1000.0;
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let pass = merged.triangle_count() > 100
        && glb.len() > 1024
        && parry_tris > 100
        && hits == 1000
        && packed.manifest.regions.len() == 64
        && loaded.payload.scene.entities.len() == 32;

    let report = json!({
        "benchmark": "phase4_authoring",
        "pass": pass,
        "greybox_csg": {
            "triangles": merged.triangle_count(),
            "mesh_gen_ms": greybox_mesh_ms,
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
            "parse_us": ptex_parse_us,
        },
        "save_slot": {
            "write_ms": save_write_ms,
            "load_ms": save_load_ms,
            "bytes": save_bytes,
            "entities": loaded.payload.scene.entities.len(),
        }
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    assert!(pass, "phase4_authoring benchmark invariants failed");
}
