//! Integration tests for all 8 open-world host/MCP tools (`world_*`).

use aether_host::{AppConfig, NativeAgentSession};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

struct WorldTmpGuard {
    rel: String,
    abs: PathBuf,
}

impl WorldTmpGuard {
    fn new(tag: &str) -> Self {
        let rel = format!(
            "target/world_tool_tests/{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let abs = project_root().join(&rel);
        let _ = fs::create_dir_all(&abs);
        Self { rel, abs }
    }
    fn rel_file(&self, name: &str) -> String {
        format!("{}/{name}", self.rel)
    }
    fn abs_file(&self, name: &str) -> PathBuf {
        self.abs.join(name)
    }
}

impl Drop for WorldTmpGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.abs);
    }
}

fn open_session() -> Box<NativeAgentSession> {
    NativeAgentSession::open_boxed(AppConfig {
        width: 160,
        height: 90,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open NativeAgentSession")
}

#[test]
fn world_tools_end_to_end_png16_import_sculpt_spline_forest_stream_and_tree_lifecycle() {
    let tmp = WorldTmpGuard::new("e2e");
    let mut session = open_session();

    // 1. Write a real 16-bit grayscale PNG heightmap (33x33) ranging from 100 m to 1200 m.
    let w = 33u32;
    let h = 33u32;
    let mut raw_be = Vec::with_capacity((w * h * 2) as usize);
    for z in 0..h {
        for x in 0..w {
            let norm = 0.08 + 0.72 * ((x + z) as f32 / (w + h - 2) as f32);
            let u = (norm.clamp(0.0, 1.0) * 65535.0).round() as u16;
            raw_be.extend_from_slice(&u.to_be_bytes());
        }
    }
    let png_path = tmp.abs_file("hm16.png");
    {
        let file = fs::File::create(&png_path).unwrap();
        let mut enc = png::Encoder::new(file, w, h);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Sixteen);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&raw_be).unwrap();
    }

    // 2. Import 16-bit PNG heightmap and export 2x2 km cells to disk.
    let init = session
        .call(
            "world_init_or_import",
            json!({
                "name": "tool_test_world",
                "world_size_m": 2000.0,
                "tile_size_m": 1000.0,
                "samples_per_tile": 33,
                "max_height_m": 1500.0,
                "heightmap_path": tmp.rel_file("hm16.png"),
                "export_dir": tmp.rel_file("cells_out")
            }),
        )
        .unwrap();
    assert_eq!(init["tile_count"], json!(4));

    // 3. Query surface + physics raycast match.
    let q0 = session
        .call("world_query_surface", json!({ "x": 500.0, "z": 500.0 }))
        .unwrap();
    let h0 = q0["surface"]["height_m"].as_f64().unwrap();
    let ray0 = q0["physics_raycast_y"].as_f64().unwrap();
    assert!((h0 - ray0).abs() < 0.25, "terrain h={h0} vs physics raycast={ray0}");

    // 4. Sculpt raise + hole (physics raycast must become null over hole!).
    let raised = session
        .call(
            "world_terrain_sculpt",
            json!({ "op": "raise", "x": 500.0, "z": 500.0, "radius_m": 80.0, "strength": 25.0 }),
        )
        .unwrap();
    assert!(raised["center_height_m"].as_f64().unwrap() > h0 + 20.0);

    session
        .call(
            "world_terrain_sculpt",
            json!({ "op": "hole", "x": 250.0, "z": 250.0, "radius_m": 50.0 }),
        )
        .unwrap();
    let q_hole = session
        .call("world_query_surface", json!({ "x": 250.0, "z": 250.0 }))
        .unwrap();
    assert_eq!(q_hole["surface"]["is_hole"], json!(true));
    assert!(
        q_hole["physics_raycast_y"].is_null(),
        "physics raycast through terrain hole must miss"
    );

    // 5. Paint layer 6 (road_asphalt) and place river spline (layer 7).
    let painted = session
        .call(
            "world_terrain_paint",
            json!({ "x": 600.0, "z": 600.0, "radius_m": 50.0, "layer": 6, "strength": 1.0 }),
        )
        .unwrap();
    assert_eq!(painted["dominant_layer"], json!(6));

    session
        .call(
            "world_place_spline",
            json!({
                "id": "river_main",
                "kind": "river",
                "points": [[100.0, 0.0, 800.0], [900.0, 0.0, 800.0]],
                "width_m": 30.0,
                "depth_m": 5.0
            }),
        )
        .unwrap();
    let q_river = session
        .call("world_query_surface", json!({ "x": 500.0, "z": 800.0 }))
        .unwrap();
    assert_eq!(q_river["surface"]["dominant_layer"], json!(7));

    // 6. Scatter procedural forest (flat-ish area) & verify 0 sparse deltas initially.
    // Paint forest layer (1) across cell (0,0) center so trees spawn reliably.
    session
        .call(
            "world_terrain_paint",
            json!({ "x": 500.0, "z": 500.0, "radius_m": 400.0, "layer": 1, "strength": 1.0 }),
        )
        .unwrap();
    let sc = session
        .call(
            "world_forest_scatter",
            json!({
                "cells": [[0, 0]],
                "density_per_km2": 10000.0,
                "min_height_m": 0.0,
                "max_height_m": 1500.0,
                "max_slope_deg": 60.0,
                "regrow_duration_s": 100.0,
                "regrow_block_radius_m": 7.5
            }),
        )
        .unwrap();
    assert!(sc["total_trees"].as_u64().unwrap() > 1000);
    assert_eq!(sc["sparse_delta_count"], json!(0));

    // 7. Cut tree -> save deltas -> reload deltas -> building blocker blocks regrowth -> remove blocker -> regrow!
    let cut = session
        .call(
            "world_tree_action",
            json!({ "action": "cut", "x": 500.0, "z": 500.0, "radius_m": 40.0 }),
        )
        .unwrap();
    let tid = cut["tree_id"].clone();
    assert_eq!(cut["stage"], json!("stump"));
    assert_eq!(cut["sparse_delta_count"], json!(1));

    let delta_rel = tmp.rel_file("forest_deltas.json");
    session
        .call("world_tree_action", json!({ "action": "save_deltas", "path": delta_rel }))
        .unwrap();
    session
        .call("world_tree_action", json!({ "action": "load_deltas", "path": delta_rel }))
        .unwrap();
    let insp1 = session
        .call("world_tree_action", json!({ "action": "inspect", "tree_id": tid }))
        .unwrap();
    assert_eq!(insp1["stage"], json!("stump"));

    // Place building blocker -> advance past regrow_duration_s -> stays blocked_stump!
    session
        .call(
            "world_tree_action",
            json!({ "action": "add_building_blocker", "blocker_id": "cabin_a", "x": 500.0, "z": 500.0, "radius_m": 50.0 }),
        )
        .unwrap();
    session
        .call("world_tree_action", json!({ "action": "advance_time", "delta_seconds": 150.0 }))
        .unwrap();
    let insp_blocked = session
        .call("world_tree_action", json!({ "action": "inspect", "tree_id": tid }))
        .unwrap();
    assert_eq!(insp_blocked["stage"], json!("blocked_stump"));

    // Remove blocker -> advance 1 s -> regrows to intact & prunes sparse delta back to 0!
    session
        .call(
            "world_tree_action",
            json!({ "action": "remove_building_blocker", "blocker_id": "cabin_a" }),
        )
        .unwrap();
    let adv = session
        .call("world_tree_action", json!({ "action": "advance_time", "delta_seconds": 1.0 }))
        .unwrap();
    assert_eq!(adv["regrown_count"], json!(1));
    assert_eq!(adv["sparse_delta_count"], json!(0));

    // 8. Stream cell (1, 1) in and out from disk.
    let s_in = session
        .call("world_stream_cell", json!({ "action": "stream_in", "cell_x": 1, "cell_z": 1 }))
        .unwrap();
    assert!(s_in["disk_bytes"].as_u64().unwrap() > 100);
    assert_eq!(s_in["loaded_cells_count"], json!(1));

    let s_out = session
        .call("world_stream_cell", json!({ "action": "stream_out", "cell_x": 1, "cell_z": 1 }))
        .unwrap();
    assert_eq!(s_out["unloaded"], json!(true));
    assert_eq!(s_out["loaded_cells_count"], json!(0));

    // 9. Verify terrain heightfield lives in the session's ONE ParryPhysicsWorld (`native_raycast` hits it).
    let q_surf = session
        .call("world_query_surface", json!({ "x": 500.0, "z": 500.0 }))
        .unwrap();
    let expected_y = q_surf["surface"]["height_m"].as_f64().unwrap();
    let native_ray = session
        .call(
            "native_raycast",
            json!({
                "origin": [500.0, expected_y + 200.0, 500.0],
                "direction": [0.0, -1.0, 0.0],
                "max_dist": 500.0
            }),
        )
        .unwrap();
    assert_eq!(
        native_ray["hit"],
        json!(true),
        "native_raycast on session.parry_world must hit sculpted terrain heightfield"
    );
    let ray_hit_y = native_ray["point"][1].as_f64().unwrap();
    assert!(
        (ray_hit_y - expected_y).abs() < 0.35,
        "native_raycast hit y={ray_hit_y} must match terrain surface {expected_y}"
    );
}

#[test]
fn world_tools_reject_invalid_schemas_layers_and_path_escapes() {
    let mut session = open_session();
    // Initialize a real open world FIRST so negative-radius, invalid-layer, and bounds tests
    // actually exercise their specific validators (not "no open world initialized").
    session
        .call(
            "world_init_or_import",
            json!({
                "world_size_m": 1000.0,
                "tile_size_m": 1000.0,
                "samples_per_tile": 33,
                "max_height_m": 1500.0
            }),
        )
        .expect("init open world before validation tests");

    let bad_cases: Vec<(&str, serde_json::Value, &str)> = vec![
        ("world_init_or_import", json!({ "bogus": 1 }), "Example:"),
        ("world_init_or_import", json!({ "export_dir": "Cargo.toml" }), "Example:"),
        ("world_init_or_import", json!({ "heightmap_path": "../outside.r16" }), "Example:"),
        ("world_init_or_import", json!({ "world_size_m": 500_000.0 }), "world_size_m"),
        ("world_init_or_import", json!({ "samples_per_tile": 513 }), "samples_per_tile"),
        (
            "world_init_or_import",
            json!({ "world_size_m": 64_000.0, "tile_size_m": 1_000.0, "samples_per_tile": 257 }),
            "256 MiB",
        ),
        (
            "world_terrain_sculpt",
            json!({ "op": "raise", "x": 500.0, "z": 500.0, "radius_m": -5.0 }),
            "radius_m",
        ),
        (
            "world_terrain_sculpt",
            json!({ "op": "raise", "x": 500.0, "z": 500.0, "radius_m": 5000.0 }),
            "radius_m",
        ),
        (
            "world_terrain_paint",
            json!({ "x": 500.0, "z": 500.0, "radius_m": 10.0, "layer": 9 }),
            "0..=7",
        ),
        (
            "world_place_spline",
            json!({
                "id": "too_long",
                "kind": "road",
                "points": [[0.0, 0.0, 0.0], [40_000.0, 0.0, 0.0]],
                "width_m": 10.0
            }),
            "exceeds maximum",
        ),
        (
            "world_place_spline",
            json!({
                "id": "too_deep",
                "kind": "river",
                "points": [[100.0, 0.0, 100.0], [200.0, 0.0, 100.0]],
                "width_m": 10.0,
                "depth_m": 250.0
            }),
            "depth_m",
        ),
        (
            "world_forest_scatter",
            json!({
                "cells": [[0, 0]],
                "density_per_km2": 1000.0,
                "exclusion_circles": (0..65).map(|i| [f64::from(i) * 5.0, 100.0, 5.0]).collect::<Vec<_>>()
            }),
            "exclusion_circles",
        ),
        (
            "world_tree_action",
            json!({ "action": "add_building_blocker", "x": 500.0, "z": 500.0, "radius_m": -3.0 }),
            "radius_m",
        ),
        ("world_tree_action", json!({ "action": "save_deltas", "path": "Cargo.toml" }), "Example:"),
        ("world_tree_action", json!({ "action": "save_deltas", "path": "target/bad.txt" }), "Example:"),
    ];
    for (tool, args, expected_substr) in bad_cases {
        let err = session
            .call(tool, args.clone())
            .expect_err(&format!("{tool} with {args} MUST fail"));
        assert!(err.contains("Example:"), "error '{err}' must include Example:");
        assert!(
            err.contains(expected_substr),
            "error '{err}' for {tool} must contain '{expected_substr}'"
        );
    }
}
