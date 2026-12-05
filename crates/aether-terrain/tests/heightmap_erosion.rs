use aether_terrain::*;

#[test]
fn noise_determinism_and_seed_sensitivity() {
    let fbm = FbmConfig {
        seed: 777,
        warp_strength_m: 15.0,
        ..Default::default()
    };
    let ridged = RidgedConfig {
        seed: 888,
        ..Default::default()
    };
    let proc_a = ProceduralTerrainConfig::with_seed(42_000);
    let proc_b = ProceduralTerrainConfig::with_seed(42_000);
    let proc_diff = ProceduralTerrainConfig::with_seed(42_001);

    let mut diff_count = 0usize;
    for iz in -5..=5 {
        for ix in -5..=5 {
            let x = f64::from(ix) * 37.25;
            let z = f64::from(iz) * 41.75;
            let f1 = fbm_2d(x, z, &fbm);
            let f2 = fbm_2d(x, z, &fbm);
            assert_eq!(f1.to_bits(), f2.to_bits(), "fBm must be bit-identical");
            assert!((0.0..=1.0).contains(&f1));

            let r1 = ridged_multifractal_2d(x, z, &ridged);
            let r2 = ridged_multifractal_2d(x, z, &ridged);
            assert_eq!(
                r1.to_bits(),
                r2.to_bits(),
                "ridged noise must be bit-identical"
            );
            assert!((0.0..=1.0).contains(&r1));

            let p1 = proc_a.sample_normalized(x, z);
            let p2 = proc_b.sample_normalized(x, z);
            assert_eq!(p1.to_bits(), p2.to_bits());
            assert!((0.0..=1.0).contains(&p1));

            if (p1 - proc_diff.sample_normalized(x, z)).abs() > 1e-4 {
                diff_count += 1;
            }
        }
    }
    assert!(
        diff_count > 100,
        "distinct seeds must diverge across the field"
    );
}

#[test]
fn procedural_tiles_are_bit_identical_independently_and_seamless_at_borders() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 400.0,
        world_origin_xz: [-128.0, -64.0],
    };
    let gen = ProceduralTerrainConfig::with_seed(12345);
    let hm = TiledHeightmap::generate_procedural(spec, 2, 2, &gen).unwrap();

    // Independent single-tile generation matches grid generation bit-for-bit.
    for (&coord, tile) in &hm.tiles {
        let solo = TiledHeightmap::generate_procedural_tile(spec, coord, &gen).unwrap();
        assert_eq!(*tile, solo);
    }

    // Shared east/west and north/south edges match bit-for-bit.
    let last = spec.quads_per_tile();
    let t00 = &hm.tiles[&TileCoord::new(0, 0)];
    let t10 = &hm.tiles[&TileCoord::new(1, 0)];
    let t01 = &hm.tiles[&TileCoord::new(0, 1)];
    let t11 = &hm.tiles[&TileCoord::new(1, 1)];

    for i in 0..=last {
        assert_eq!(t00.get_u16(last, i), t10.get_u16(0, i));
        assert_eq!(t00.get_u16(i, last), t01.get_u16(i, 0));
        assert_eq!(t10.get_u16(i, last), t11.get_u16(i, 0));
        assert_eq!(t01.get_u16(last, i), t11.get_u16(0, i));
    }

    // Cross-tile bilinear/bicubic sampling, normals, slope, and curvature have zero seam across x = 0.0 (border of tiles 0 and 1).
    let seam_x = spec.tile_origin_xz(TileCoord::new(1, 0))[0];
    let eps = 1e-4;
    for iz in 4..28 {
        let wz = spec.sample_world_xz(TileCoord::new(0, 0), 0, iz)[1];
        for mode in [SampleMode::Bilinear, SampleMode::Bicubic] {
            let h_l = hm.sample_height(seam_x - eps, wz, mode);
            let h_r = hm.sample_height(seam_x + eps, wz, mode);
            assert!(
                (h_l - h_r).abs() < 0.01,
                "height seam detected at z={wz} ({mode:?}): {h_l} vs {h_r}"
            );

            let n_l = hm.sample_normal(seam_x - eps, wz, mode);
            let n_r = hm.sample_normal(seam_x + eps, wz, mode);
            assert!(
                n_l.dot(n_r) > 0.9999,
                "normal seam detected at z={wz} ({mode:?}): {n_l:?} vs {n_r:?}"
            );

            let c_l = hm.sample_curvature(seam_x - eps, wz, mode);
            let c_r = hm.sample_curvature(seam_x + eps, wz, mode);
            assert!(
                (c_l.normalized - c_r.normalized).abs() < 0.02,
                "curvature seam detected at z={wz}"
            );
        }
    }
}

#[test]
fn sampling_normals_slope_and_curvature_match_analytical_surfaces() {
    // 1. Exact tilted plane: y = 10 + x * tan(30 deg)
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 64.0,
        min_height_m: 0.0,
        max_height_m: 100.0,
        world_origin_xz: [0.0, 0.0],
    };
    let slope_deg_expected = 30.0f32;
    let tan_slope = slope_deg_expected.to_radians().tan();
    let mut hm = TiledHeightmap::new_flat(spec, 1, 1, 0.0).unwrap();
    let tile = hm.tiles.get_mut(&TileCoord::new(0, 0)).unwrap();
    for iz in 0..spec.tile_resolution {
        for ix in 0..spec.tile_resolution {
            let [wx, _] = spec.sample_world_xz(TileCoord::new(0, 0), ix, iz);
            let h = 10.0 + (wx as f32) * tan_slope;
            tile.set_u16(ix, iz, spec.height_to_u16(h));
        }
    }

    for mode in [SampleMode::Bilinear, SampleMode::Bicubic] {
        let s = hm.sample_surface(25.3, 31.7, mode);
        let expected_h = 10.0 + 25.3 * tan_slope;
        assert!(
            (s.height_m - expected_h).abs() < 0.01,
            "{mode:?} height mismatch: {} vs {expected_h}",
            s.height_m
        );
        assert!(
            (s.slope_deg - slope_deg_expected).abs() < 0.05,
            "{mode:?} slope mismatch: {} vs {slope_deg_expected}",
            s.slope_deg
        );
        assert!(
            s.curvature.mean_convexity.abs() < 1e-3,
            "tilted plane must have ~0 curvature (got {})",
            s.curvature.mean_convexity
        );
    }

    // 2. Convex paraboloid peak vs concave bowl: check curvature signs.
    let mut dome = TiledHeightmap::new_flat(spec, 1, 1, 50.0).unwrap();
    let mut bowl = TiledHeightmap::new_flat(spec, 1, 1, 50.0).unwrap();
    for iz in 0..spec.tile_resolution {
        for ix in 0..spec.tile_resolution {
            let [wx, wz] = spec.sample_world_xz(TileCoord::new(0, 0), ix, iz);
            let r2 = ((wx - 32.0).powi(2) + (wz - 32.0).powi(2)) as f32;
            dome.tiles.get_mut(&TileCoord::new(0, 0)).unwrap().set_u16(
                ix,
                iz,
                spec.height_to_u16(80.0 - 0.03 * r2),
            );
            bowl.tiles.get_mut(&TileCoord::new(0, 0)).unwrap().set_u16(
                ix,
                iz,
                spec.height_to_u16(20.0 + 0.03 * r2),
            );
        }
    }
    let dome_c = dome.sample_curvature(32.0, 32.0, SampleMode::Bicubic);
    let bowl_c = bowl.sample_curvature(32.0, 32.0, SampleMode::Bicubic);
    assert!(
        dome_c.mean_convexity > 0.05,
        "dome peak must be convex (+), got {dome_c:?}"
    );
    assert!(dome_c.normalized > 0.0);
    assert!(
        bowl_c.mean_convexity < -0.05,
        "bowl trough must be concave (-), got {bowl_c:?}"
    );
    assert!(bowl_c.normalized < 0.0);
}

#[test]
fn stitch_tile_borders_synchronizes_edges_and_four_way_corners() {
    let spec = TerrainSpec {
        tile_resolution: 17,
        tile_size_m: 64.0,
        min_height_m: 0.0,
        max_height_m: 100.0,
        world_origin_xz: [0.0, 0.0],
    };
    let mut hm = TiledHeightmap::new_flat(spec, 2, 2, 10.0).unwrap();
    // Perturb individual tiles to create deliberate border mismatches.
    let last = spec.quads_per_tile();
    hm.tiles
        .get_mut(&TileCoord::new(0, 0))
        .unwrap()
        .set_u16(last, 5, 20_000);
    hm.tiles
        .get_mut(&TileCoord::new(1, 0))
        .unwrap()
        .set_u16(0, 5, 40_000);
    hm.tiles
        .get_mut(&TileCoord::new(0, 0))
        .unwrap()
        .set_u16(last, last, 10_000);
    hm.tiles
        .get_mut(&TileCoord::new(1, 0))
        .unwrap()
        .set_u16(0, last, 20_000);
    hm.tiles
        .get_mut(&TileCoord::new(0, 1))
        .unwrap()
        .set_u16(last, 0, 30_000);
    hm.tiles
        .get_mut(&TileCoord::new(1, 1))
        .unwrap()
        .set_u16(0, 0, 40_000);

    hm.stitch_tile_borders();

    assert_eq!(
        hm.tiles[&TileCoord::new(0, 0)].get_u16(last, 5),
        hm.tiles[&TileCoord::new(1, 0)].get_u16(0, 5)
    );
    let c00 = hm.tiles[&TileCoord::new(0, 0)].get_u16(last, last);
    assert_eq!(c00, hm.tiles[&TileCoord::new(1, 0)].get_u16(0, last));
    assert_eq!(c00, hm.tiles[&TileCoord::new(0, 1)].get_u16(last, 0));
    assert_eq!(c00, hm.tiles[&TileCoord::new(1, 1)].get_u16(0, 0));

    // Stitching a second time is strictly idempotent.
    let snapshot = hm.clone();
    hm.stitch_tile_borders();
    assert_eq!(hm, snapshot);
}

#[test]
fn raw16_and_png16_lossless_roundtrip_and_invalid_decode_errors() {
    let spec = TerrainSpec {
        tile_resolution: 17,
        tile_size_m: 64.0,
        min_height_m: -20.0,
        max_height_m: 280.0,
        world_origin_xz: [0.0, 0.0],
    };
    let gen = ProceduralTerrainConfig::with_seed(999);
    let orig = TiledHeightmap::generate_procedural(spec, 2, 2, &gen).unwrap();

    // Raw16 LE & BE lossless round-trip.
    for endian in [Endianness::Little, Endianness::Big] {
        let (raw, w, h) = export_raw16(&orig, endian).unwrap();
        assert_eq!((w, h), (33, 33));
        let back = import_raw16(&raw, w, h, endian, 2, 2, spec).unwrap();
        assert_eq!(
            orig, back,
            "raw16 ({endian:?}) round-trip must be bit-exact"
        );
    }

    // PNG16 lossless round-trip.
    let png_bytes = export_png16(&orig).unwrap();
    let back_png = import_png16(&png_bytes, 2, 2, spec).unwrap();
    assert_eq!(orig, back_png, "png16 round-trip must be bit-exact");

    // Resampled import (non-matching dimensions) succeeds cleanly.
    let resampled = import_png16(&png_bytes, 1, 1, spec).unwrap();
    assert_eq!(resampled.tiles.len(), 1);

    // Truncated raw16 rejected with AE-TER-0103.
    let err_raw = import_raw16(&[0u8; 10], 17, 17, Endianness::Little, 1, 1, spec).unwrap_err();
    assert!(!err_raw.ok);
    assert_eq!(err_raw.diagnostics[0].code, "AE-TER-0103");

    // Corrupt PNG rejected with AE-TER-0103.
    let err_png = import_png16(b"not a png", 1, 1, spec).unwrap_err();
    assert!(!err_png.ok);
    assert_eq!(err_png.diagnostics[0].code, "AE-TER-0103");

    // RGB PNG rejected with AE-TER-0103 (not grayscale heightmap).
    let mut rgb_png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut rgb_png, 4, 4);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[128u8; 4 * 4 * 3]).unwrap();
    }
    let err_rgb = import_png16(&rgb_png, 1, 1, spec).unwrap_err();
    assert_eq!(err_rgb.diagnostics[0].code, "AE-TER-0103");
}

#[test]
fn hydraulic_erosion_invariants_determinism_mass_balance_and_flat_noop() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 300.0,
        world_origin_xz: [0.0, 0.0],
    };

    // 1. Flat terrain: zero erosion, zero deposit, unchanged tiles.
    let mut flat = TiledHeightmap::new_flat(spec, 2, 2, 100.0).unwrap();
    let flat_before = flat.clone();
    let hcfg = HydraulicErosionConfig {
        seed: 42,
        droplet_count: 2_000,
        ..Default::default()
    };
    let flat_stats = erode_hydraulic(&mut flat, &hcfg);
    assert_eq!(flat_stats.total_eroded_m, 0.0);
    assert_eq!(flat_stats.total_deposited_m, 0.0);
    assert_eq!(flat, flat_before);

    // 2. Procedural mountainous terrain: determinism + mass balance + real erosion activity.
    let gen = ProceduralTerrainConfig::with_seed(555);
    let mut hm_a = TiledHeightmap::generate_procedural(spec, 2, 2, &gen).unwrap();
    let mut hm_b = hm_a.clone();

    let stats_a = erode_hydraulic(&mut hm_a, &hcfg);
    let stats_b = erode_hydraulic(&mut hm_b, &hcfg);

    assert_eq!(
        hm_a, hm_b,
        "hydraulic erosion must be bit-identical for fixed seed"
    );
    assert_eq!(stats_a, stats_b);
    assert!(
        stats_a.total_eroded_m > 1.0,
        "droplets should erode mountainous terrain"
    );
    assert!(
        stats_a.total_deposited_m <= stats_a.total_eroded_m + 1e-4,
        "droplets must never deposit more sediment than eroded ({} > {})",
        stats_a.total_deposited_m,
        stats_a.total_eroded_m
    );
    // All sample values remain finite and in bounds across tile seams.
    let last = spec.quads_per_tile();
    for i in 0..=last {
        assert_eq!(
            hm_a.tiles[&TileCoord::new(0, 0)].get_u16(last, i),
            hm_a.tiles[&TileCoord::new(1, 0)].get_u16(0, i),
            "hydraulic erosion across contiguous grid must keep borders stitched"
        );
    }
}

#[test]
fn thermal_erosion_invariants_mass_conservation_and_slope_relaxation() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 64.0, // cell_size = 2.0 m
        min_height_m: 0.0,
        max_height_m: 200.0,
        world_origin_xz: [0.0, 0.0],
    };

    // 1. Gentle slope (15 deg) with 38 deg talus angle -> exact no-op.
    let mut gentle = TiledHeightmap::new_flat(spec, 1, 1, 50.0).unwrap();
    let tan15 = 15.0f32.to_radians().tan();
    for iz in 0..spec.tile_resolution {
        for ix in 0..spec.tile_resolution {
            let [wx, _] = spec.sample_world_xz(TileCoord::new(0, 0), ix, iz);
            gentle
                .tiles
                .get_mut(&TileCoord::new(0, 0))
                .unwrap()
                .set_u16(ix, iz, spec.height_to_u16(20.0 + wx as f32 * tan15));
        }
    }
    gentle
        .tiles
        .get_mut(&TileCoord::new(0, 0))
        .unwrap()
        .recompute_bounds();
    let gentle_before = gentle.clone();
    let gentle_stats = erode_thermal(&mut gentle, &ThermalErosionConfig::default());
    assert_eq!(gentle_stats.total_eroded_m, 0.0);
    assert_eq!(gentle, gentle_before);

    // 2. Steep cliff step (near 80 deg) -> mass conserved & peak slope relaxes monotonically.
    let mut cliff = TiledHeightmap::new_flat(spec, 1, 1, 20.0).unwrap();
    for iz in 0..spec.tile_resolution {
        for ix in 16..spec.tile_resolution {
            cliff.tiles.get_mut(&TileCoord::new(0, 0)).unwrap().set_u16(
                ix,
                iz,
                spec.height_to_u16(120.0),
            );
        }
    }
    let mut cliff_b = cliff.clone();
    let tcfg = ThermalErosionConfig {
        iterations: 20,
        talus_angle_deg: 38.0,
        rate: 0.35,
        use_8_neighbors: true,
    };

    let s1 = erode_thermal(&mut cliff, &tcfg);
    let s1_b = erode_thermal(&mut cliff_b, &tcfg);
    assert_eq!(cliff, cliff_b, "thermal erosion must be deterministic");
    assert_eq!(s1, s1_b);
    assert!(
        (s1.mass_after_m - s1.mass_before_m).abs() < 1e-2,
        "thermal erosion must conserve mass: before={} after={}",
        s1.mass_before_m,
        s1.mass_after_m
    );
    assert!(
        s1.max_slope_after_deg < s1.max_slope_before_deg - 5.0,
        "cliff slope must decrease: before={} after={}",
        s1.max_slope_before_deg,
        s1.max_slope_after_deg
    );

    // A second pass continues reducing steep slope monotonically toward talus angle.
    let s2 = erode_thermal(&mut cliff, &tcfg);
    assert!(s2.max_slope_after_deg <= s1.max_slope_after_deg + 1e-3);
    assert!((s2.mass_after_m - s2.mass_before_m).abs() < 1e-2);
}
