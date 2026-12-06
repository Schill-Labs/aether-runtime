//! Game-ready gate. Fixtures are text or built here. No large binaries.

use std::fs;
use std::path::PathBuf;

use aether_assetkit::gameready::{gameready, read_obj, GameAsset};
use aether_assetkit::run;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/gameready")
        .join(name)
}

fn hashes(asset: &GameAsset, class: &str) -> (String, String, String) {
    let mut out = Vec::new();
    for _ in 0..3 {
        let mut copy = asset.clone();
        let report = gameready(&mut copy, class, false);
        out.push(report.stats["hash"].as_str().unwrap().to_string());
    }
    (out[0].clone(), out[1].clone(), out[2].clone())
}

fn extent(positions: &[[f32; 3]]) -> f32 {
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    (0..3).map(|i| max[i] - min[i]).fold(0.0, f32::max)
}

#[test]
fn centimetre_crate_normalizes_to_metres() {
    let bytes = fs::read(fixture("cm_crate.obj")).unwrap();
    let mut asset = read_obj("cm_crate.obj", &bytes).unwrap();
    assert!(
        extent(&asset.positions) > 50.0,
        "fixture is not centimetre scale"
    );
    let report = gameready(&mut asset, "prop", true);
    let largest = extent(&asset.positions);
    assert!((largest - 1.0).abs() < 1e-3, "expected 1 m, got {largest}");
    assert!(asset.positions.iter().all(|p| p[1] >= -1e-4));
    let (a, b, c) = hashes(&read_obj("cm_crate.obj", &bytes).unwrap(), "prop");
    assert_eq!(a, b);
    assert_eq!(b, c);
    assert!(report.diagnostics.iter().any(|d| d.code == "AE-GEN-0101"));
}

#[test]
fn degenerate_triangle_is_ae_gen_0201() {
    let bytes = fs::read(fixture("degenerate.obj")).unwrap();
    let mut asset = read_obj("degenerate.obj", &bytes).unwrap();
    let report = gameready(&mut asset, "prop", false);
    assert!(
        report.diagnostics.iter().any(|d| d.code == "AE-GEN-0201"),
        "{:?}",
        report
            .diagnostics
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>()
    );
    let (a, b, c) = hashes(&read_obj("degenerate.obj", &bytes).unwrap(), "prop");
    assert_eq!(a, b);
    assert_eq!(b, c);
}

#[test]
fn mixamo_body_covers_at_least_095() {
    let mut asset = GameAsset::new("SK_Mixamo");
    asset.bones = [
        "mixamorig:Hips",
        "mixamorig:Spine",
        "mixamorig:Spine2",
        "mixamorig:Neck",
        "mixamorig:Head",
        "mixamorig:LeftShoulder",
        "mixamorig:LeftArm",
        "mixamorig:LeftForeArm",
        "mixamorig:LeftHand",
        "mixamorig:RightShoulder",
        "mixamorig:RightArm",
        "mixamorig:RightForeArm",
        "mixamorig:RightHand",
        "mixamorig:LeftUpLeg",
        "mixamorig:LeftLeg",
        "mixamorig:LeftFoot",
        "mixamorig:LeftToeBase",
        "mixamorig:RightUpLeg",
        "mixamorig:RightLeg",
        "mixamorig:RightFoot",
        "mixamorig:RightToeBase",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    asset.positions.push([0.0, 1.0, 0.0]);
    asset.weights.push([1.0, 0.0, 0.0, 0.0]);
    let report = gameready(&mut asset, "character", false);
    let coverage = report.stats["humanoid_coverage"].as_f64().unwrap();
    assert!(coverage >= 0.95, "coverage {coverage}");
    assert!(report.diagnostics.iter().all(|d| d.code != "AE-GEN-0603"));
    let (a, b, c) = hashes(&asset, "character");
    assert_eq!(a, b);
    assert_eq!(b, c);
}

#[test]
fn zero_weight_and_bad_uv_and_baked_light_are_flagged() {
    let mut baked = GameAsset::new("baked");
    for i in 0..8 {
        let y = i as f32 / 7.0;
        baked.positions.push([i as f32 * 0.1, y, 0.0]);
        baked.normals.push([0.0, y * 2.0 - 1.0, 0.0]);
        let luma = (y * 220.0) as u8;
        baked.albedo.push([luma, luma, luma]);
    }
    baked
        .indices
        .extend_from_slice(&[0, 1, 2, 2, 3, 4, 4, 5, 6]);
    let report = gameready(&mut baked, "prop", false);
    assert!(report.diagnostics.iter().any(|d| d.code == "AE-GEN-0501"));

    let mut folded = GameAsset::new("folded");
    // Shared edge, both thirds on the same side of the projection, so one chart overlaps.
    folded.positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.5, 0.1, 0.5],
        [0.5, 0.4, 0.3],
    ];
    folded.indices = vec![0, 1, 2, 0, 1, 3];
    let report = gameready(&mut folded, "prop", false);
    assert!(
        report.diagnostics.iter().any(|d| d.code == "AE-GEN-0410"),
        "uv2 quality {}",
        report.stats["uv2_quality"]
    );
    assert_eq!(report.stats["uv2_shipped"], false);

    let mut rig = GameAsset::new("zero");
    rig.bones.push("mixamorig:Hips".into());
    rig.positions.push([0.0, 1.0, 0.0]);
    rig.weights.push([0.0, 0.0, 0.0, 0.0]);
    let report = gameready(&mut rig, "character", false);
    assert!(report.diagnostics.iter().any(|d| d.code == "AE-GEN-0603"));
}

#[test]
fn trellis_soup_lods_to_budget_and_hulls() {
    let asset = trellis(800, 750);
    assert_eq!(asset.triangle_count(), 1_200_000);
    let mut hashes = Vec::new();
    for _ in 0..3 {
        let mut copy = asset.clone();
        let report = gameready(&mut copy, "hero", false);
        let budget = report.stats["budget"].as_u64().unwrap();
        let lod = report.stats["lod_triangles"].as_u64().unwrap();
        let hulls = report.stats["hulls"].as_u64().unwrap();
        let low = (budget as f64 * 0.95) as u64;
        let high = (budget as f64 * 1.05) as u64;
        assert!(
            (low..=high).contains(&lod),
            "lod {lod} outside {low}..={high} (budget {budget})"
        );
        assert!((1..=16).contains(&hulls), "hulls {hulls}");
        hashes.push(report.stats["hash"].as_str().unwrap().to_string());
    }
    assert_eq!(hashes[0], hashes[1]);
    assert_eq!(hashes[1], hashes[2]);
}

#[test]
fn cli_apply_rewrites_the_centimetre_crate() {
    let src = fixture("cm_crate.obj");
    let dir = std::env::temp_dir().join(format!(
        "aether-gameready-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("SM_Crate.obj");
    fs::copy(&src, &obj).unwrap();
    let output = run(&[
        "gameready".into(),
        obj.display().to_string(),
        "--class".into(),
        "prop".into(),
        "--apply".into(),
        "--json".into(),
    ]);
    assert_eq!(output.code, 1, "{}", output.body);
    let doc: serde_json::Value = serde_json::from_str(&output.body).unwrap();
    assert_eq!(doc["command"], "gameready");
    assert_eq!(doc["class"], "prop");
    assert_eq!(doc["apply"], true);
    let written = read_obj("SM_Crate.obj", &fs::read(&obj).unwrap()).unwrap();
    let largest = extent(&written.positions);
    assert!((largest - 1.0).abs() < 1e-3, "wrote {largest} m");
    assert!(dir.join("SM_Crate.obj.collision.json").is_file());
}

fn trellis(nx: u32, nz: u32) -> GameAsset {
    let mut asset = GameAsset::new("trellis");
    let stride_x = nx + 1;
    for z in 0..=nz {
        for x in 0..=nx {
            let fx = x as f32 / nx as f32;
            let fz = z as f32 / nz as f32;
            let y = 0.15 * (fx * 12.0).sin() * (fz * 9.0).cos() + 0.05 * (fx * 40.0).sin();
            asset.positions.push([fx * 2.0, y + 0.2, fz * 2.0]);
        }
    }
    asset.indices.reserve((nx as usize) * (nz as usize) * 6);
    for z in 0..nz {
        for x in 0..nx {
            let i = z * stride_x + x;
            let row = stride_x;
            asset
                .indices
                .extend_from_slice(&[i, i + 1, i + row, i + 1, i + row + 1, i + row]);
        }
    }
    asset.normals = vec![[0.0, 1.0, 0.0]; asset.positions.len()];
    asset
}
