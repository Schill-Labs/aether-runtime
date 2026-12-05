//! Deterministic integration tests for multi-level LOD chains, runtime LOD selection,
//! hysteresis, `lod_bias`, and `aether-asset fix` wiring. Bench-free.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use aether_assetkit::gameready::{
    generate_lod_chain, lod_chain_json, lod_manifest_path, lod_path, read_obj, write_obj,
    GameAsset, LodChain, LodChainConfig, LOD_CHAIN_SCHEMA,
};
use aether_assetkit::run;
use aether_core::lod::{LodCamera, LodGroup, LodSelectionState};
use aether_core::world_doc::{EntityId, MeshRef, Transform, UnifiedEntity};
use serde_json::Value;

static SCRATCH_ID: AtomicU64 = AtomicU64::new(0);

fn scratch(name: &str) -> PathBuf {
    let n = SCRATCH_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "aether-lod-chain-{name}-{}-{n}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Generate a closed unit icosphere subdivided `subdivisions` times (sub=3 => 1280 tris).
fn make_subdivided_sphere(subdivisions: usize) -> GameAsset {
    let phi = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let raw_verts: [[f32; 3]; 12] = [
        [-1.0, phi, 0.0],
        [1.0, phi, 0.0],
        [-1.0, -phi, 0.0],
        [1.0, -phi, 0.0],
        [0.0, -1.0, phi],
        [0.0, 1.0, phi],
        [0.0, -1.0, -phi],
        [0.0, 1.0, -phi],
        [phi, 0.0, -1.0],
        [phi, 0.0, 1.0],
        [-phi, 0.0, -1.0],
        [-phi, 0.0, 1.0],
    ];
    let normalize = |p: [f32; 3]| -> [f32; 3] {
        let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        [p[0] / l, p[1] / l, p[2] / l]
    };
    let mut positions: Vec<[f32; 3]> = raw_verts.into_iter().map(normalize).collect();
    let mut tris: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];

    for _ in 0..subdivisions {
        let mut midpoints: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut next_tris = Vec::with_capacity(tris.len() * 4);
        let mut get_mid = |a: u32, b: u32, pos: &mut Vec<[f32; 3]>| -> u32 {
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(&idx) = midpoints.get(&key) {
                return idx;
            }
            let pa = pos[a as usize];
            let pb = pos[b as usize];
            let m = normalize([
                0.5 * (pa[0] + pb[0]),
                0.5 * (pa[1] + pb[1]),
                0.5 * (pa[2] + pb[2]),
            ]);
            let idx = pos.len() as u32;
            pos.push(m);
            midpoints.insert(key, idx);
            idx
        };
        for [a, b, c] in tris {
            let ab = get_mid(a, b, &mut positions);
            let bc = get_mid(b, c, &mut positions);
            let ca = get_mid(c, a, &mut positions);
            next_tris.push([a, ab, ca]);
            next_tris.push([b, bc, ab]);
            next_tris.push([c, ca, bc]);
            next_tris.push([ab, bc, ca]);
        }
        tris = next_tris;
    }

    let mut asset = GameAsset::new("subdivided_sphere");
    asset.normals = positions.clone();
    asset.uvs = positions
        .iter()
        .map(|p| [0.5 + p[2].atan2(p[0]) / TAU, 0.5 - p[1].asin() / PI])
        .collect();
    asset.positions = positions;
    for t in tris {
        asset.indices.extend_from_slice(&t);
    }
    asset
}

/// Generate a flat `nx x nz` grid plane in `y = 0` with an explicit interior UV seam along `x = 0`
/// where vertices share 3D positions but split into two disjoint UV charts (`[0.0..0.4]` vs `[0.6..1.0]`).
fn make_grid_plane_with_uv_seam(nx: u32, nz: u32) -> GameAsset {
    assert!(nx >= 2 && nx.is_multiple_of(2));
    let half = nx / 2;
    let mut asset = GameAsset::new("grid_plane_uv_seam");

    // Left chart: x in [0..=half], u in [0.0..=0.4]
    let left_stride = half + 1;
    for iz in 0..=nz {
        let fz = iz as f32 / nz as f32;
        for ix in 0..=half {
            let fx = ix as f32 / nx as f32;
            let u = (ix as f32 / half as f32) * 0.4;
            asset.positions.push([fx * 2.0 - 1.0, 0.0, fz * 2.0 - 1.0]);
            asset.normals.push([0.0, 1.0, 0.0]);
            asset.uvs.push([u, fz]);
        }
    }
    for iz in 0..nz {
        for ix in 0..half {
            let i = iz * left_stride + ix;
            asset.indices.extend_from_slice(&[
                i,
                i + left_stride,
                i + 1,
                i + 1,
                i + left_stride,
                i + left_stride + 1,
            ]);
        }
    }

    // Right chart: x in [half..=nx], duplicated seam vertices at ix == half, u in [0.6..=1.0]
    let right_base = asset.positions.len() as u32;
    let right_stride = (nx - half) + 1;
    for iz in 0..=nz {
        let fz = iz as f32 / nz as f32;
        for ix in half..=nx {
            let fx = ix as f32 / nx as f32;
            let u = 0.6 + ((ix - half) as f32 / (nx - half) as f32) * 0.4;
            asset.positions.push([fx * 2.0 - 1.0, 0.0, fz * 2.0 - 1.0]);
            asset.normals.push([0.0, 1.0, 0.0]);
            asset.uvs.push([u, fz]);
        }
    }
    for iz in 0..nz {
        for lx in 0..(nx - half) {
            let i = right_base + iz * right_stride + lx;
            asset.indices.extend_from_slice(&[
                i,
                i + right_stride,
                i + 1,
                i + 1,
                i + right_stride,
                i + right_stride + 1,
            ]);
        }
    }

    asset
}

/// Generate a closed thin cylinder (`radius << height`) along Y with radial & height subdivisions.
fn make_thin_cylinder(radial: u32, height_segs: u32, radius: f32, height: f32) -> GameAsset {
    let mut asset = GameAsset::new("thin_cylinder");
    let half_h = height * 0.5;

    for iy in 0..=height_segs {
        let v = iy as f32 / height_segs as f32;
        let y = -half_h + v * height;
        for ir in 0..radial {
            let theta = (ir as f32 / radial as f32) * TAU;
            let (s, c) = theta.sin_cos();
            asset.positions.push([radius * c, y, radius * s]);
            asset.normals.push([c, 0.0, s]);
            asset.uvs.push([ir as f32 / radial as f32, v]);
        }
    }
    for iy in 0..height_segs {
        let row0 = iy * radial;
        let row1 = (iy + 1) * radial;
        for ir in 0..radial {
            let next = (ir + 1) % radial;
            let a = row0 + ir;
            let b = row0 + next;
            let c = row1 + ir;
            let d = row1 + next;
            asset.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    // Bottom & top caps.
    let bot_center = asset.positions.len() as u32;
    asset.positions.push([0.0, -half_h, 0.0]);
    asset.normals.push([0.0, -1.0, 0.0]);
    asset.uvs.push([0.5, 0.5]);
    for ir in 0..radial {
        let next = (ir + 1) % radial;
        asset.indices.extend_from_slice(&[bot_center, ir, next]);
    }

    let top_center = asset.positions.len() as u32;
    asset.positions.push([0.0, half_h, 0.0]);
    asset.normals.push([0.0, 1.0, 0.0]);
    asset.uvs.push([0.5, 0.5]);
    let top_row = height_segs * radial;
    for ir in 0..radial {
        let next = (ir + 1) % radial;
        asset
            .indices
            .extend_from_slice(&[top_center, top_row + next, top_row + ir]);
    }

    asset
}

fn assert_chain_invariants(chain: &LodChain, label: &str, expect_nonzero_error: bool) {
    assert_eq!(
        chain.levels.len(),
        4,
        "{label}: expected 4 levels, got {} (stop_reason={:?})",
        chain.levels.len(),
        chain.stop_reason
    );
    assert!(!chain.stopped_early, "{label}: stopped early unexpectedly");
    assert_eq!(chain.levels[0].error.max_error, 0.0);
    assert_eq!(chain.levels[0].error.rms_error, 0.0);
    assert_eq!(chain.levels[0].screen_size_threshold, 1.0);

    for i in 1..chain.levels.len() {
        let prev = &chain.levels[i - 1];
        let curr = &chain.levels[i];
        assert!(
            curr.mesh.triangle_count < prev.mesh.triangle_count,
            "{label}: triangles not strictly decreasing at LOD{i}: {} vs {}",
            curr.mesh.triangle_count,
            prev.mesh.triangle_count
        );
        assert!(
            curr.error.max_error + 1e-6 >= prev.error.max_error,
            "{label}: max_error not monotonic at LOD{i}: {} < {}",
            curr.error.max_error,
            prev.error.max_error
        );
        assert!(
            curr.error.rms_error + 1e-6 >= prev.error.rms_error,
            "{label}: rms_error not monotonic at LOD{i}: {} < {}",
            curr.error.rms_error,
            prev.error.rms_error
        );
        assert!(
            curr.screen_size_threshold < prev.screen_size_threshold
                && curr.screen_size_threshold > 0.0,
            "{label}: thresholds not strictly decreasing at LOD{i}: {} vs {}",
            curr.screen_size_threshold,
            prev.screen_size_threshold
        );
    }

    if expect_nonzero_error {
        let last = chain.levels.last().unwrap();
        assert!(
            last.error.max_error > 0.0 && last.error.rms_error > 0.0,
            "{label}: expected positive geometric error on coarsest curved LOD, got {:?}",
            last.error
        );
    }
}

fn assert_chain_deterministic(asset: &GameAsset, config: &LodChainConfig, label: &str) {
    let a = generate_lod_chain(asset, config);
    let b = generate_lod_chain(asset, config);
    assert_eq!(a.content_hash, b.content_hash, "{label}: hash mismatch");
    assert_eq!(
        lod_chain_json(&a, None),
        lod_chain_json(&b, None),
        "{label}: manifest json bytes differ"
    );
    assert_eq!(a.levels.len(), b.levels.len());
    for i in 0..a.levels.len() {
        let obj_a = write_obj(&a.level_to_asset(i).unwrap());
        let obj_b = write_obj(&b.level_to_asset(i).unwrap());
        assert_eq!(obj_a, obj_b, "{label}: OBJ bytes differ at LOD{i}");
    }
}

#[test]
fn subdivided_sphere_chain_and_runtime_selection() {
    let sphere = make_subdivided_sphere(3);
    assert_eq!(sphere.triangle_count(), 1280);
    let config = LodChainConfig::default();
    let chain = generate_lod_chain(&sphere, &config);

    assert_chain_invariants(&chain, "sphere", true);
    assert_chain_deterministic(&sphere, &config, "sphere");

    // Wire generated chain directly into runtime LodGroup and exercise selection, hysteresis, bias.
    let group: LodGroup = chain
        .to_lod_group(None)
        .with_hysteresis(0.05)
        .with_cross_fade_width(0.10);
    let fov_deg = 60.0_f32;
    let tan_half = (fov_deg.to_radians() * 0.5).tan();
    let cam_at_screen_size = |sz: f32| -> LodCamera {
        let dist = chain.bounds.radius / (sz * tan_half);
        LodCamera::new([0.0, 0.0, dist], fov_deg, 1920, 1080)
    };

    // Moving steadily farther transitions 0 -> 1 -> 2 -> 3.
    let mut state = LodSelectionState::default();
    let t1 = group.levels[1].screen_size_threshold;
    let t2 = group.levels[2].screen_size_threshold;
    let t3 = group.levels[3].screen_size_threshold;
    let probes = [
        (t1 * 1.4, 0),
        (0.5 * (t1 + t2), 1),
        (0.5 * (t2 + t3), 2),
        (t3 * 0.4, 3),
    ];
    for (sz, expected) in probes {
        let sel = group.select(group.bounds, &cam_at_screen_size(sz), &mut state, 0.0);
        assert_eq!(
            sel.level,
            expected,
            "screen_size={sz} thresholds={:?}",
            [t1, t2, t3]
        );
    }

    // Hysteresis at LOD0/LOD1 boundary t1: oscillating ±3% around t1 must not flip-flop.
    let mut hyst_state = LodSelectionState::default();
    let start = group.select(
        group.bounds,
        &cam_at_screen_size(t1 * 1.25),
        &mut hyst_state,
        0.0,
    );
    assert_eq!(start.level, 0);
    for factor in [1.0, 0.97, 1.03, 0.96, 1.02, 0.97] {
        let sel = group.select(
            group.bounds,
            &cam_at_screen_size(t1 * factor),
            &mut hyst_state,
            0.0,
        );
        assert_eq!(
            sel.level, 0,
            "flip-flopped while in LOD0 at factor={factor}"
        );
    }
    let dropped = group.select(
        group.bounds,
        &cam_at_screen_size(t1 * 0.92),
        &mut hyst_state,
        0.0,
    );
    assert_eq!(dropped.level, 1);
    for factor in [0.96, 1.0, 1.04, 0.98, 1.03] {
        let sel = group.select(
            group.bounds,
            &cam_at_screen_size(t1 * factor),
            &mut hyst_state,
            0.0,
        );
        assert_eq!(sel.level, 1, "flip-flopped back to LOD0 at factor={factor}");
    }

    // world_doc MeshRef.lod_bias shifts selection coarser (+) and finer (-).
    let mid_cam = cam_at_screen_size(0.5 * (t1 + t2));
    let mut entity = UnifiedEntity::new(EntityId(42), "Sphere");
    entity.transform = Transform::default();
    entity.world_matrix = entity.transform.local_matrix().to_cols_array_2d();
    entity.mesh = Some(MeshRef {
        lod_bias: 0.0,
        ..Default::default()
    });
    let neutral =
        group.select_for_entity(&entity, &mid_cam, &mut LodSelectionState::default(), 0.0);
    assert_eq!(neutral.level, 1);

    entity.mesh.as_mut().unwrap().lod_bias = 3.0;
    let coarser =
        group.select_for_entity(&entity, &mid_cam, &mut LodSelectionState::default(), 0.0);
    assert!(
        coarser.level > neutral.level,
        "positive lod_bias should pick coarser LOD: {} vs {}",
        coarser.level,
        neutral.level
    );

    entity.mesh.as_mut().unwrap().lod_bias = -3.0;
    let finer = group.select_for_entity(&entity, &mid_cam, &mut LodSelectionState::default(), 0.0);
    assert!(
        finer.level < neutral.level,
        "negative lod_bias should pick finer LOD: {} vs {}",
        finer.level,
        neutral.level
    );
}

#[test]
fn grid_plane_with_uv_seam_monotonic_and_reports_seam_api_limit() {
    let plane = make_grid_plane_with_uv_seam(20, 20);
    assert_eq!(plane.triangle_count(), 800);
    let config = LodChainConfig::default();
    let chain = generate_lod_chain(&plane, &config);

    assert_chain_invariants(&chain, "grid_plane_uv_seam", false);
    assert_chain_deterministic(&plane, &config, "grid_plane_uv_seam");

    // Flat plane has zero out-of-plane error across all levels.
    for lvl in &chain.levels {
        assert!(
            lvl.error.max_error <= 1e-4,
            "flat plane should stay planar, got {} at LOD{}",
            lvl.error.max_error,
            lvl.level
        );
    }

    // Seam & border detector identifies both the interior UV seam (20 edges) and open perimeter (80 edges),
    // and honestly reports that simplify_mesh_lod cannot lock borders/UV seams.
    assert_eq!(chain.seam_report.source_uv_seam_edges, 20);
    assert_eq!(chain.seam_report.source_border_edges, 80);
    assert!(!chain.seam_report.api_supports_seam_lock);
    assert!(
        !chain.seam_report.notes.is_empty(),
        "expected seam/border API limitation note"
    );
}

#[test]
fn thin_cylinder_chain_strictly_monotonic_and_deterministic() {
    // 32 radial x 4 height segments = 320 tris; 25% (80) and 12.5% (40) must simplify the
    // circular cross-section (128 tris minimum with all 32 radial columns intact), producing
    // measurable radial geometric error alongside strictly decreasing counts and thresholds.
    let cyl = make_thin_cylinder(32, 4, 0.08, 2.0);
    assert_eq!(cyl.triangle_count(), 32 * 4 * 2 + 64);
    let config = LodChainConfig::default();
    let chain = generate_lod_chain(&cyl, &config);

    assert_chain_invariants(&chain, "thin_cylinder", true);
    assert_chain_deterministic(&cyl, &config, "thin_cylinder");
}

#[test]
fn chain_stops_early_when_mesh_cannot_reduce_further() {
    let mut tiny = GameAsset::new("tetra");
    tiny.positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.5, 0.0, 1.0],
        [0.5, 1.0, 0.5],
    ];
    tiny.normals = vec![[0.0, 1.0, 0.0]; 4];
    tiny.indices = vec![0, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0];

    let config = LodChainConfig {
        ratios: vec![1.0, 0.5, 0.25, 0.125, 0.08, 0.05],
        ..LodChainConfig::default()
    };
    let chain = generate_lod_chain(&tiny, &config);
    assert!(chain.stopped_early, "expected early stop on 4-tri mesh");
    assert!(chain.stop_reason.is_some());
    assert!(!chain.levels.is_empty());
    assert!(chain.levels.len() < config.ratios.len());
    for i in 1..chain.levels.len() {
        assert!(chain.levels[i].mesh.triangle_count < chain.levels[i - 1].mesh.triangle_count);
    }
}

#[test]
fn fix_applies_lod_chain_for_over_budget_and_missing_lods() {
    let dir = scratch("fix_chain");
    let sphere = make_subdivided_sphere(3); // 1280 tris, diameter 2.0 m (within standard scale)
    let mesh_path = dir.join("SM_Sphere.obj");
    fs::write(&mesh_path, write_obj(&sphere)).unwrap();
    fs::write(
        dir.join("aether.rules.json"),
        r#"{"schema":"aether.rules.v1","budgets":{"mesh.tris.max":{"default":400,"prop":400},"lod.min_levels":4}}"#,
    )
    .unwrap();

    // 1. Validate flags both AE-VAL-0201 (too many tris) and AE-VAL-0405 (too few LODs).
    let before = run(&[
        "validate".into(),
        dir.display().to_string(),
        "--json".into(),
    ]);
    assert_eq!(before.code, 1, "{}", before.body);
    let before_doc: Value = serde_json::from_str(&before.body).unwrap();
    let before_codes: Vec<&str> = before_doc["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(before_codes.contains(&"AE-VAL-0201"), "{before_codes:?}");
    assert!(before_codes.contains(&"AE-VAL-0405"), "{before_codes:?}");

    // 2. Dry run reports both fixes without writing files.
    let dry = run(&[
        "fix".into(),
        dir.display().to_string(),
        "--dry-run".into(),
        "--json".into(),
    ]);
    let dry_doc: Value = serde_json::from_str(&dry.body).unwrap();
    let dry_fixes: Vec<&str> = dry_doc["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["fix"].as_str().unwrap())
        .collect();
    assert!(dry_fixes.contains(&"decimate_to_budget"), "{dry_fixes:?}");
    assert!(dry_fixes.contains(&"generate_lods"), "{dry_fixes:?}");
    assert!(!lod_path(&mesh_path, 1).exists());
    assert!(!lod_manifest_path(&mesh_path).exists());

    // 3. Real fix decimates LOD0 <= 400 tris, emits monotonic LOD1..3 and manifest, and passes validate.
    let fixed = run(&["fix".into(), dir.display().to_string(), "--json".into()]);
    assert_eq!(fixed.code, 0, "{}", fixed.body);

    let lod0 = read_obj("SM_Sphere.obj", &fs::read(&mesh_path).unwrap()).unwrap();
    assert!(
        lod0.triangle_count() <= 400 && lod0.triangle_count() > 0,
        "expected decimated LOD0 <= 400 tris, got {}",
        lod0.triangle_count()
    );

    let mut prev_tris = lod0.triangle_count();
    for lvl in 1..=3 {
        let p = lod_path(&mesh_path, lvl);
        assert!(p.is_file(), "missing {}", p.display());
        let m = read_obj(&p.display().to_string(), &fs::read(&p).unwrap()).unwrap();
        assert!(
            m.triangle_count() < prev_tris && m.triangle_count() > 0,
            "LOD{lvl} tris {} not strictly less than {}",
            m.triangle_count(),
            prev_tris
        );
        prev_tris = m.triangle_count();
    }

    let manifest_path = lod_manifest_path(&mesh_path);
    assert!(manifest_path.is_file(), "missing .lods.json manifest");
    let manifest: Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).expect("valid json manifest");
    assert_eq!(manifest["schema"], LOD_CHAIN_SCHEMA);
    let group: LodGroup =
        serde_json::from_value(manifest["lod_group"].clone()).expect("LodGroup roundtrip");
    assert_eq!(group.levels.len(), 4);
    for i in 1..group.levels.len() {
        assert!(group.levels[i].screen_size_threshold < group.levels[i - 1].screen_size_threshold);
    }

    // 4. Re-validate has neither AE-VAL-0201 nor AE-VAL-0405.
    let after = run(&[
        "validate".into(),
        dir.display().to_string(),
        "--json".into(),
    ]);
    assert_eq!(after.code, 0, "{}", after.body);
    let after_doc: Value = serde_json::from_str(&after.body).unwrap();
    let after_codes: Vec<&str> = after_doc["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(!after_codes.contains(&"AE-VAL-0201"), "{after_codes:?}");
    assert!(!after_codes.contains(&"AE-VAL-0405"), "{after_codes:?}");
}
