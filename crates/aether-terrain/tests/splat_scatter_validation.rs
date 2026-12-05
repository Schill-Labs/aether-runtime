use aether_terrain::*;
use glam::Vec3;
use std::path::PathBuf;

fn build_alpine_test_terrain() -> (TiledHeightmap, SplatMap) {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 420.0,
        world_origin_xz: [0.0, 0.0],
    };
    let gen = ProceduralTerrainConfig::with_seed(2026);
    let mut hm = TiledHeightmap::generate_procedural(spec, 2, 2, &gen).unwrap();
    erode_thermal(
        &mut hm,
        &ThermalErosionConfig {
            iterations: 8,
            talus_angle_deg: 42.0,
            rate: 0.3,
            use_8_neighbors: true,
        },
    );
    let splat_rules = SplatRuleSet::default_alpine_forest();
    let splat = SplatMap::generate_auto(&hm, &splat_rules, 2026).unwrap();
    (hm, splat)
}

#[test]
fn splat_auto_layering_weights_normalize_respect_slope_height_and_paint_cleanly() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 450.0,
        world_origin_xz: [0.0, 0.0],
    };
    // Build deterministic synthetic profile:
    // z < 32: flat valley at h=12m (sand)
    // 32 <= z < 64: gentle meadow at h=80m (grass)
    // 64 <= z < 96: steep 55 deg cliff ramp (cliff rock)
    // z >= 96: high flat alpine plateau at h=380m (alpine snow)
    let mut hm = TiledHeightmap::new_flat(spec, 1, 1, 0.0).unwrap();
    let tile = hm.tiles.get_mut(&TileCoord::new(0, 0)).unwrap();
    for iz in 0..spec.tile_resolution {
        let wz = spec.sample_world_xz(TileCoord::new(0, 0), 0, iz)[1] as f32;
        let h = if wz < 32.0 {
            12.0
        } else if wz < 64.0 {
            80.0
        } else if wz < 96.0 {
            80.0 + (wz - 64.0) * 1.6 // ~58 deg steep cliff
        } else {
            380.0
        };
        let raw = spec.height_to_u16(h);
        for ix in 0..spec.tile_resolution {
            tile.set_u16(ix, iz, raw);
        }
    }

    let rules = SplatRuleSet::default_alpine_forest();
    let mut splat = SplatMap::generate_auto(&hm, &rules, 77).unwrap();

    // Every single vertex u8 weight array must sum strictly to 255.
    for tile in splat.tiles.values() {
        for w in &tile.weights {
            let sum: u32 = w.iter().map(|&b| u32::from(b)).sum();
            assert_eq!(sum, 255, "quantized splat weights must sum to 255");
        }
    }

    // Check dominant layers in each biome zone.
    let (dom_sand, _) = splat.dominant_layer(64.0, 12.0);
    assert_eq!(dom_sand, rules.layer_index("riverbed_sand").unwrap());

    let (dom_grass, _) = splat.dominant_layer(64.0, 48.0);
    assert_eq!(dom_grass, rules.layer_index("meadow_grass").unwrap());

    let (dom_cliff, _) = splat.dominant_layer(64.0, 80.0);
    assert_eq!(dom_cliff, rules.layer_index("cliff_rock").unwrap());

    let (dom_snow, _) = splat.dominant_layer(64.0, 114.0);
    assert_eq!(dom_snow, rules.layer_index("alpine_snow").unwrap());

    // Manual paint override replaces meadow with cliff_rock inside circle while preserving sum == 255.
    let cliff_idx = rules.layer_index("cliff_rock").unwrap();
    splat.paint_circle(64.0, 48.0, 12.0, cliff_idx, 1.0, 0.25);
    let (dom_painted, w_painted) = splat.dominant_layer(64.0, 48.0);
    assert_eq!(dom_painted, cliff_idx);
    assert!(w_painted > 0.95);
    for w in &splat.tiles[&TileCoord::new(0, 0)].weights {
        assert_eq!(w.iter().map(|&b| u32::from(b)).sum::<u32>(), 255);
    }
}

#[test]
fn scatter_respects_slope_altitude_and_all_exclusion_mask_kinds() {
    let (hm, splat) = build_alpine_test_terrain();

    let circle_center = [80.0, 80.0];
    let circle_radius = 18.0f32;
    let rect_min = [140.0, 40.0];
    let rect_max = [175.0, 75.0];
    let poly = vec![[30.0, 160.0], [70.0, 160.0], [70.0, 200.0], [30.0, 200.0]];
    let road_pts = vec![[0.0, 120.0], [256.0, 120.0]];
    let road_hw = 8.0f32;

    let rules = ScatterRuleSet {
        schema: SCATTER_SCHEMA.into(),
        world_seed: 12345,
        scatter_tile_size_m: 64.0,
        max_instances_per_tile: 50_000,
        exclusion_masks: vec![
            ExclusionMask::Circle {
                id: "clearing".into(),
                center_xz: circle_center,
                radius_m: circle_radius,
                tags: vec!["clearing".into()],
            },
            ExclusionMask::Rect {
                id: "pad".into(),
                min_xz: rect_min,
                max_xz: rect_max,
                tags: vec!["building".into()],
            },
            ExclusionMask::Polygon {
                id: "courtyard".into(),
                vertices_xz: poly.clone(),
                tags: vec!["courtyard".into()],
            },
            ExclusionMask::SplineCorridor {
                id: "road".into(),
                points_xz: road_pts.clone(),
                half_width_m: road_hw,
                tags: vec!["road".into()],
            },
            ExclusionMask::LayerExclusion {
                id: "no_cliff".into(),
                layer_index: 3,
                min_weight: 0.5,
                tags: vec!["cliff".into()],
            },
        ],
        species: vec![SpeciesRule {
            id: "test_pine".into(),
            asset_id: "assets/pine.glb".into(),
            category: ScatterCategory::Tree,
            seed_salt: 42,
            priority: 10,
            density_per_m2: 0.12,
            min_slope_deg: 2.0,
            max_slope_deg: 24.0,
            min_altitude_m: 35.0,
            max_altitude_m: 220.0,
            curvature_range: None,
            allowed_layers: vec![],
            excluded_mask_tags: vec![], // empty => respect ALL exclusion masks
            placement: PlacementMode::PoissonDisk {
                min_distance_m: 2.5,
                attempts: 8,
            },
            avoid_higher_priority_radius_m: 0.0,
            scale_range: [0.8, 1.3],
            non_uniform_scale_jitter: 0.0,
            yaw_range_deg: [0.0, 360.0],
            pitch_roll_jitter_deg: 0.0,
            align_to_normal: 0.0,
            sink_offset_m: 0.0,
            lod: ScatterLodConfig::default(),
            wind: SpeciesWindParams::conifer_tree(),
        }],
    };
    assert!(rules.validate().ok);

    let generator = ScatterGenerator::new(&rules);
    let mut total_checked = 0usize;
    for tz in 0..4 {
        for tx in 0..4 {
            let out = generator.generate_tile(&hm, Some(&splat), TileCoord::new(tx, tz));
            for inst in &out.instances {
                total_checked += 1;
                let x = inst.position[0];
                let z = inst.position[2];
                let surf = hm.sample_surface(x, z, SampleMode::Bilinear);
                assert!(
                    surf.height_m >= 35.0 - 1e-4 && surf.height_m <= 220.0 + 1e-4,
                    "altitude rule violated: {}",
                    surf.height_m
                );
                assert!(
                    surf.slope_deg >= 2.0 - 1e-3 && surf.slope_deg <= 24.0 + 1e-3,
                    "slope rule violated: {}",
                    surf.slope_deg
                );
                // Circle exclusion
                let d_circ =
                    ((x - circle_center[0]).powi(2) + (z - circle_center[1]).powi(2)).sqrt();
                assert!(d_circ > f64::from(circle_radius) - 1e-6);
                // Rect exclusion
                assert!(
                    !(x >= rect_min[0] && x <= rect_max[0] && z >= rect_min[1] && z <= rect_max[1])
                );
                // Polygon exclusion
                assert!(!((30.0..=70.0).contains(&x) && (160.0..=200.0).contains(&z)));
                // Spline road corridor exclusion
                assert!((z - 120.0).abs() > f64::from(road_hw) - 1e-6);
                // Layer exclusion
                let w = splat.sample_weights(x, z);
                assert!(
                    w[3] < 0.5,
                    "layer exclusion violated: cliff weight {}",
                    w[3]
                );
                // Scale range respected
                assert!(inst.scale[0] >= 0.8 - 1e-6 && inst.scale[0] <= 1.3 + 1e-6);
            }
        }
    }
    assert!(
        total_checked > 100,
        "expected substantial spawned instances to verify rules (got {total_checked})"
    );
}

#[test]
fn poisson_min_distance_and_tile_boundary_seamlessness_across_neighbors() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 200.0,
        world_origin_xz: [0.0, 0.0],
    };
    // Flat terrain ensures every candidate passes slope/altitude so borders are maximally stressed!
    let hm = TiledHeightmap::new_flat(spec, 2, 2, 50.0).unwrap();

    let min_dist_tree = 4.0f32;
    let min_dist_rock = 2.0f32;
    let avoid_r = 2.5f32;

    let rules = ScatterRuleSet {
        schema: SCATTER_SCHEMA.into(),
        world_seed: 987_654,
        scatter_tile_size_m: 64.0,
        max_instances_per_tile: 50_000,
        exclusion_masks: vec![],
        species: vec![
            SpeciesRule {
                id: "oak".into(),
                asset_id: "assets/oak.glb".into(),
                category: ScatterCategory::Tree,
                seed_salt: 11,
                priority: 100,
                density_per_m2: 0.08, // saturates Poisson packing at r=4m
                min_slope_deg: 0.0,
                max_slope_deg: 45.0,
                min_altitude_m: 0.0,
                max_altitude_m: 200.0,
                curvature_range: None,
                allowed_layers: vec![],
                excluded_mask_tags: vec![],
                placement: PlacementMode::PoissonDisk {
                    min_distance_m: min_dist_tree,
                    attempts: 10,
                },
                avoid_higher_priority_radius_m: 0.0,
                scale_range: [1.0, 1.2],
                non_uniform_scale_jitter: 0.0,
                yaw_range_deg: [0.0, 360.0],
                pitch_roll_jitter_deg: 0.0,
                align_to_normal: 0.0,
                sink_offset_m: 0.0,
                lod: ScatterLodConfig::default(),
                wind: SpeciesWindParams::deciduous_tree(),
            },
            SpeciesRule {
                id: "boulder".into(),
                asset_id: "assets/boulder.glb".into(),
                category: ScatterCategory::Rock,
                seed_salt: 22,
                priority: 50,
                density_per_m2: 0.15,
                min_slope_deg: 0.0,
                max_slope_deg: 45.0,
                min_altitude_m: 0.0,
                max_altitude_m: 200.0,
                curvature_range: None,
                allowed_layers: vec![],
                excluded_mask_tags: vec![],
                placement: PlacementMode::PoissonDisk {
                    min_distance_m: min_dist_rock,
                    attempts: 8,
                },
                avoid_higher_priority_radius_m: avoid_r,
                scale_range: [0.8, 1.4],
                non_uniform_scale_jitter: 0.1,
                yaw_range_deg: [0.0, 360.0],
                pitch_roll_jitter_deg: 5.0,
                align_to_normal: 1.0,
                sink_offset_m: 0.1,
                lod: ScatterLodConfig::default(),
                wind: SpeciesWindParams::static_prop(),
            },
        ],
    };
    let gen = ScatterGenerator::new(&rules);

    // Generate 2x2 adjacent scatter tiles (64m each -> [0..128) x [0..128)) and check determinism.
    let mut all_trees = Vec::new();
    let mut all_rocks = Vec::new();
    for tz in 0..2 {
        for tx in 0..2 {
            let coord = TileCoord::new(tx, tz);
            let out_a = gen.generate_tile(&hm, None, coord);
            let out_b = gen.generate_tile(&hm, None, coord);
            assert_eq!(
                out_a.instances, out_b.instances,
                "tile regeneration must be bit-identical"
            );
            assert_eq!(out_a.tile_seed, out_b.tile_seed);

            for inst in &out_a.instances {
                assert!(inst.position[0] >= out_a.min_xz[0] && inst.position[0] < out_a.max_xz[0]);
                assert!(inst.position[2] >= out_a.min_xz[1] && inst.position[2] < out_a.max_xz[1]);
                if inst.species_index == 0 {
                    all_trees.push(*inst);
                } else {
                    all_rocks.push(*inst);
                }
            }
        }
    }
    assert!(
        all_trees.len() > 250,
        "expected dense tree coverage (got {})",
        all_trees.len()
    );
    assert!(
        all_rocks.len() > 400,
        "expected dense rock coverage (got {})",
        all_rocks.len()
    );

    // 1. Strict pairwise Poisson minimum distance across ALL 4 tiles (interior + N/S/E/W + diagonal borders)!
    for (i, a) in all_trees.iter().enumerate() {
        for b in &all_trees[(i + 1)..] {
            let d = ((a.position[0] - b.position[0]).powi(2)
                + (a.position[2] - b.position[2]).powi(2))
            .sqrt();
            assert!(
                d >= f64::from(min_dist_tree) - 1e-6,
                "tree Poisson violation across tiles: d={d} < {min_dist_tree} between {:?} and {:?}",
                a.position,
                b.position
            );
        }
    }
    for (i, a) in all_rocks.iter().enumerate() {
        for b in &all_rocks[(i + 1)..] {
            let d = ((a.position[0] - b.position[0]).powi(2)
                + (a.position[2] - b.position[2]).powi(2))
            .sqrt();
            assert!(
                d >= f64::from(min_dist_rock) - 1e-6,
                "rock Poisson violation across tiles: d={d} < {min_dist_rock}"
            );
        }
    }

    // 2. Strict cross-species avoidance across tile borders!
    for rock in &all_rocks {
        for tree in &all_trees {
            let d = ((rock.position[0] - tree.position[0]).powi(2)
                + (rock.position[2] - tree.position[2]).powi(2))
            .sqrt();
            assert!(
                d >= f64::from(avoid_r) - 1e-6,
                "rock violated tree avoidance radius across tiles: d={d} < {avoid_r}"
            );
        }
    }

    // 3. No artificial density seam along x = 64.0 boundary strip vs interior strip.
    let seam_count = all_trees
        .iter()
        .filter(|t| (t.position[0] - 64.0).abs() <= 6.0)
        .count();
    let interior_count = all_trees
        .iter()
        .filter(|t| (t.position[0] - 32.0).abs() <= 6.0)
        .count();
    let ratio = seam_count as f64 / interior_count.max(1) as f64;
    assert!(
        (0.65..=1.45).contains(&ratio),
        "tile boundary strip density diverged from interior: seam={seam_count} interior={interior_count} ratio={ratio:.2}"
    );
}

#[test]
fn clumped_poisson_exhibits_higher_spatial_variance_and_respects_min_distance() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 100.0,
        world_origin_xz: [0.0, 0.0],
    };
    let hm = TiledHeightmap::new_flat(spec, 2, 2, 20.0).unwrap();

    let make_rules = |placement: PlacementMode| ScatterRuleSet {
        schema: SCATTER_SCHEMA.into(),
        world_seed: 31415,
        scatter_tile_size_m: 128.0,
        max_instances_per_tile: 50_000,
        exclusion_masks: vec![],
        species: vec![SpeciesRule {
            id: "sp".into(),
            asset_id: "assets/sp.glb".into(),
            category: ScatterCategory::Shrub,
            seed_salt: 1,
            priority: 1,
            density_per_m2: 0.04,
            min_slope_deg: 0.0,
            max_slope_deg: 45.0,
            min_altitude_m: 0.0,
            max_altitude_m: 100.0,
            curvature_range: None,
            allowed_layers: vec![],
            excluded_mask_tags: vec![],
            placement,
            avoid_higher_priority_radius_m: 0.0,
            scale_range: [1.0, 1.0],
            non_uniform_scale_jitter: 0.0,
            yaw_range_deg: [0.0, 360.0],
            pitch_roll_jitter_deg: 0.0,
            align_to_normal: 0.0,
            sink_offset_m: 0.0,
            lod: ScatterLodConfig::default(),
            wind: SpeciesWindParams::shrub(),
        }],
    };

    let uniform_rules = make_rules(PlacementMode::PoissonDisk {
        min_distance_m: 2.0,
        attempts: 8,
    });
    let clumped_rules = make_rules(PlacementMode::ClumpedPoisson {
        min_distance_m: 2.0,
        cluster_radius_m: 18.0,
        cluster_density_scale: 3.5,
        background_density_scale: 0.03,
        cluster_threshold: 0.54,
        attempts: 8,
    });

    let u_out =
        ScatterGenerator::new(&uniform_rules).generate_tile(&hm, None, TileCoord::new(0, 0));
    let c_out =
        ScatterGenerator::new(&clumped_rules).generate_tile(&hm, None, TileCoord::new(0, 0));
    assert!(c_out.instances.len() > 50);

    // ClumpedPoisson still strictly enforces min_distance_m = 2.0m.
    for (i, a) in c_out.instances.iter().enumerate() {
        for b in &c_out.instances[(i + 1)..] {
            let d = ((a.position[0] - b.position[0]).powi(2)
                + (a.position[2] - b.position[2]).powi(2))
            .sqrt();
            assert!(d >= 2.0 - 1e-6);
        }
    }

    // Measure index of dispersion (variance / mean) across an 8x8 grid of 16m quadrats.
    let dispersion = |insts: &[ScatterInstance]| -> f64 {
        let mut counts = [0.0f64; 64];
        for inst in insts {
            let bx = ((inst.position[0] / 16.0).floor() as usize).min(7);
            let bz = ((inst.position[2] / 16.0).floor() as usize).min(7);
            counts[bz * 8 + bx] += 1.0;
        }
        let mean = counts.iter().sum::<f64>() / 64.0;
        let var = counts.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / 64.0;
        var / mean.max(1e-6)
    };
    let disp_u = dispersion(&u_out.instances);
    let disp_c = dispersion(&c_out.instances);
    assert!(
        disp_c > disp_u * 2.0,
        "clumped scatter should have much higher dispersion than uniform Poisson (clumped={disp_c:.2}, uniform={disp_u:.2})"
    );
}

#[test]
fn align_to_normal_spatial_hash_wind_and_lod_classification() {
    // 1. Tilted 30-deg plane to test align_to_normal = 0.0 vs 1.0.
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 64.0,
        min_height_m: 0.0,
        max_height_m: 100.0,
        world_origin_xz: [0.0, 0.0],
    };
    let tan30 = 30.0f32.to_radians().tan();
    let mut hm = TiledHeightmap::new_flat(spec, 1, 1, 0.0).unwrap();
    for iz in 0..spec.tile_resolution {
        for ix in 0..spec.tile_resolution {
            let [wx, _] = spec.sample_world_xz(TileCoord::new(0, 0), ix, iz);
            hm.tiles.get_mut(&TileCoord::new(0, 0)).unwrap().set_u16(
                ix,
                iz,
                spec.height_to_u16(10.0 + wx as f32 * tan30),
            );
        }
    }
    let expected_normal = Vec3::new(-tan30, 1.0, 0.0).normalize();

    let make_sp = |id: &str, align: f32| SpeciesRule {
        id: id.into(),
        asset_id: "a.glb".into(),
        category: ScatterCategory::Grass,
        seed_salt: 1,
        priority: 1,
        density_per_m2: 0.25,
        min_slope_deg: 0.0,
        max_slope_deg: 45.0,
        min_altitude_m: 0.0,
        max_altitude_m: 100.0,
        curvature_range: None,
        allowed_layers: vec![],
        excluded_mask_tags: vec![],
        placement: PlacementMode::JitteredGrid {
            cell_size_m: 8.0,
            jitter: 0.2,
        },
        avoid_higher_priority_radius_m: 0.0,
        scale_range: [1.0, 1.0],
        non_uniform_scale_jitter: 0.0,
        yaw_range_deg: [0.0, 360.0],
        pitch_roll_jitter_deg: 0.0,
        align_to_normal: align,
        sink_offset_m: 0.0,
        lod: ScatterLodConfig {
            lod_distances_m: vec![20.0, 50.0],
            cull_distance_m: 200.0,
            use_impostor: true,
            impostor_distance_m: Some(100.0),
            cast_shadows_max_lod: 0,
        },
        wind: SpeciesWindParams::meadow_grass(),
    };

    let rules = ScatterRuleSet {
        schema: SCATTER_SCHEMA.into(),
        world_seed: 1,
        scatter_tile_size_m: 64.0,
        max_instances_per_tile: 10_000,
        exclusion_masks: vec![],
        species: vec![make_sp("upright", 0.0), make_sp("aligned", 1.0)],
    };
    let out = ScatterGenerator::new(&rules).generate_tile(&hm, None, TileCoord::new(0, 0));
    let mut checked_up = 0;
    let mut checked_al = 0;
    for inst in &out.instances {
        let q = glam::Quat::from_array(inst.rotation);
        let local_up = q * Vec3::Y;
        if inst.species_index == 0 {
            assert!(local_up.dot(Vec3::Y) > 0.9999);
            checked_up += 1;
        } else if inst.position[0] > 4.0 && inst.position[0] < 60.0 {
            assert!(
                local_up.dot(expected_normal) > 0.999,
                "aligned up {local_up:?} vs expected {expected_normal:?}"
            );
            checked_al += 1;
        }
    }
    assert!(checked_up > 10 && checked_al > 10);

    // 2. Spatial hash matches brute-force linear scan identically.
    let qx = 31.5;
    let qz = 27.2;
    let rad = 14.0;
    let sh_hits = out.spatial_index.query_radius(qx, qz, rad);
    let mut brute: Vec<(usize, f64)> = out
        .instances
        .iter()
        .enumerate()
        .filter_map(|(i, inst)| {
            let d = ((inst.position[0] - qx).powi(2) + (inst.position[2] - qz).powi(2)).sqrt();
            (d <= rad).then_some((i, d))
        })
        .collect();
    brute.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    assert_eq!(sh_hits.len(), brute.len());
    for ((_, &idx, d), (bi, bd)) in sh_hits.iter().zip(brute.iter()) {
        assert_eq!(idx, *bi);
        assert!((d - bd).abs() < 1e-9);
    }

    // 3. Wind-to-jiggle conversion stays within aether-core::jiggle bounds.
    let grass_jiggle = SpeciesWindParams::meadow_grass().to_jiggle_params([12.0, 0.5, -4.0], 6.0);
    assert!(grass_jiggle
        .wind
        .iter()
        .all(|v| (-100.0..=100.0).contains(v)));
    assert!((0.0..=50.0).contains(&grass_jiggle.wind_variation));
    assert!((0.0..=1.0).contains(&grass_jiggle.stiffness));
    assert!((0.0..=80.0).contains(&grass_jiggle.damping));
    assert!((0.0..=40.0).contains(&grass_jiggle.drag));
    assert!((0.0..=1.0).contains(&grass_jiggle.inertia));
    assert_eq!(
        SpeciesWindParams::static_prop()
            .to_jiggle_params([20.0, 0.0, 0.0], 10.0)
            .wind,
        [0.0; 3]
    );
    let gpu_u = SpeciesWindParams::conifer_tree().to_gpu_uniform();
    assert_eq!(bytemuck::bytes_of(&gpu_u).len(), 32);

    // 4. LOD + impostor classification transitions monotonically.
    let lod = &rules.species[0].lod;
    assert_eq!(lod.classify(5.0), InstanceLod::MeshLod(0));
    assert_eq!(lod.classify(25.0), InstanceLod::MeshLod(1));
    assert_eq!(lod.classify(75.0), InstanceLod::MeshLod(2));
    assert_eq!(lod.classify(120.0), InstanceLod::Impostor);
    assert_eq!(lod.classify(250.0), InstanceLod::Culled);
}

#[test]
fn sample_json_rule_files_validate_cleanly_and_generate_forest_rocks_grass() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let splat_text =
        std::fs::read_to_string(root.join("docs/terrain/sample-splat-rules.json")).unwrap();
    let scatter_text =
        std::fs::read_to_string(root.join("docs/terrain/sample-scatter-rules.json")).unwrap();

    let splat_rules =
        SplatRuleSet::from_json(&splat_text).expect("sample splat rules must validate");
    let scatter_rules =
        ScatterRuleSet::from_json(&scatter_text).expect("sample scatter rules must validate");

    let cross = validate_scatter_against_splat(&scatter_rules, &splat_rules);
    assert!(
        cross.ok && cross.diagnostics.is_empty(),
        "cross validation found issues: {cross}"
    );

    // Round-trip JSON serialization stays valid and equal.
    let roundtrip = ScatterRuleSet::from_json(&scatter_rules.to_json_pretty().unwrap()).unwrap();
    assert_eq!(scatter_rules, roundtrip);

    // Execute real scatter over procedural eroded alpine terrain!
    let (hm, _) = build_alpine_test_terrain();
    let splat = SplatMap::generate_auto(&hm, &splat_rules, 2026).unwrap();
    let gen = ScatterGenerator::new(&scatter_rules);

    let mut total_by_cat = [0usize; 3]; // tree, rock, grass
    for tz in 0..4 {
        for tx in 0..4 {
            let out = gen.generate_tile(&hm, Some(&splat), TileCoord::new(tx, tz));
            for (si, &cnt) in out.counts_by_species.iter().enumerate() {
                match scatter_rules.species[si].category {
                    ScatterCategory::Tree => total_by_cat[0] += cnt,
                    ScatterCategory::Rock => total_by_cat[1] += cnt,
                    ScatterCategory::Grass => total_by_cat[2] += cnt,
                    _ => {}
                }
            }
        }
    }
    assert!(total_by_cat[0] > 0, "sample rules must spawn forest trees");
    assert!(total_by_cat[1] > 0, "sample rules must spawn rocks");
    assert!(total_by_cat[2] > 0, "sample rules must spawn grass");
}

#[test]
fn validation_emits_all_expected_ae_ter_codes() {
    // AE-TER-0001: malformed JSON
    let e_parse = ScatterRuleSet::from_json("{ bad json").unwrap_err();
    assert_eq!(e_parse.diagnostics[0].code, "AE-TER-0001");

    // AE-TER-0002: wrong schema
    let mut bad_splat = SplatRuleSet::default_alpine_forest();
    bad_splat.schema = "aether.terrain.splat.v99".into();
    assert!(bad_splat
        .validate()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-TER-0002"));

    // AE-TER-0101 & AE-TER-0102: bad TerrainSpec
    let bad_spec = TerrainSpec {
        tile_resolution: 64, // not 2^k + 1
        tile_size_m: -10.0,
        min_height_m: 100.0,
        max_height_m: 50.0,
        world_origin_xz: [f64::NAN, 0.0],
    };
    let r_spec = bad_spec.validate();
    assert!(!r_spec.ok);
    assert!(r_spec.diagnostics.iter().any(|d| d.code == "AE-TER-0101"));
    assert!(r_spec.diagnostics.iter().any(|d| d.code == "AE-TER-0102"));

    // AE-TER-0201 & AE-TER-0202: empty splat layers and bad layer range
    let empty_splat = SplatRuleSet {
        schema: SPLAT_SCHEMA.into(),
        fallback_layer: 0,
        layers: vec![],
    };
    assert!(empty_splat
        .validate()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-TER-0202"));

    let mut bad_layer = SplatRuleSet::default_alpine_forest();
    bad_layer.layers[0].slope_range_deg = [50.0, 10.0];
    assert!(bad_layer
        .validate()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-TER-0201"));

    // AE-TER-0301, 0302, 0303, 0304, 0305, 0401, 0402
    let mut sp1 = SpeciesRule {
        id: "dup_tree".into(),
        asset_id: "tree.glb".into(),
        category: ScatterCategory::Tree,
        seed_salt: 1,
        priority: 1,
        density_per_m2: 2.0, // exceeds packing limit for min_distance_m = 2.0 -> AE-TER-0401 warning
        min_slope_deg: 40.0,
        max_slope_deg: 10.0, // invalid -> AE-TER-0301
        min_altitude_m: 0.0,
        max_altitude_m: 100.0,
        curvature_range: None,
        allowed_layers: vec![LayerWeightFilter {
            layer_index: 7, // out of range for 6-layer splat -> AE-TER-0402
            min_weight: 0.2,
        }],
        excluded_mask_tags: vec![],
        placement: PlacementMode::PoissonDisk {
            min_distance_m: 2.0,
            attempts: 8,
        },
        avoid_higher_priority_radius_m: 0.0,
        scale_range: [0.5, 1.5],
        non_uniform_scale_jitter: 0.0,
        yaw_range_deg: [0.0, 360.0],
        pitch_roll_jitter_deg: 0.0,
        align_to_normal: 0.0,
        sink_offset_m: 0.0,
        lod: ScatterLodConfig {
            lod_distances_m: vec![80.0, 40.0], // non-monotonic -> AE-TER-0303
            cull_distance_m: 100.0,
            use_impostor: true,
            impostor_distance_m: None, // missing -> AE-TER-0303
            cast_shadows_max_lod: 0,
        },
        wind: SpeciesWindParams {
            stiffness: 2.5, // out of 0..=1 -> AE-TER-0304
            ..SpeciesWindParams::conifer_tree()
        },
    };
    let sp2 = sp1.clone(); // duplicate id -> AE-TER-0302
    sp1.min_slope_deg = 40.0;

    let bad_scatter = ScatterRuleSet {
        schema: SCATTER_SCHEMA.into(),
        world_seed: 1,
        scatter_tile_size_m: 64.0,
        max_instances_per_tile: 1000,
        exclusion_masks: vec![ExclusionMask::Circle {
            id: "bad_c".into(),
            center_xz: [0.0, 0.0],
            radius_m: -5.0, // invalid -> AE-TER-0305
            tags: vec![],
        }],
        species: vec![sp1, sp2],
    };

    let rep = bad_scatter.validate();
    assert!(!rep.ok);
    for code in [
        "AE-TER-0301",
        "AE-TER-0302",
        "AE-TER-0303",
        "AE-TER-0304",
        "AE-TER-0305",
        "AE-TER-0401",
    ] {
        assert!(
            rep.diagnostics.iter().any(|d| d.code == code),
            "expected diagnostic code {code}, got: {rep}"
        );
    }

    let splat_rules = SplatRuleSet::default_alpine_forest();
    let cross = validate_scatter_against_splat(&bad_scatter, &splat_rules);
    assert!(cross.diagnostics.iter().any(|d| d.code == "AE-TER-0402"));
}

#[test]
fn terrain_project_doc_roundtrip_and_gpu_instance_buffer_packing() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let splat_rules = SplatRuleSet::from_json(
        &std::fs::read_to_string(root.join("docs/terrain/sample-splat-rules.json")).unwrap(),
    )
    .unwrap();
    let scatter_rules = ScatterRuleSet::from_json(
        &std::fs::read_to_string(root.join("docs/terrain/sample-scatter-rules.json")).unwrap(),
    )
    .unwrap();

    let project = TerrainProjectDoc {
        schema: TERRAIN_CONFIG_SCHEMA.into(),
        spec: TerrainSpec::default(),
        procedural: Some(ProceduralTerrainConfig::with_seed(123)),
        hydraulic_erosion: Some(HydraulicErosionConfig::default()),
        thermal_erosion: Some(ThermalErosionConfig::default()),
        splat_rules: Some(splat_rules),
        scatter_rules: Some(scatter_rules.clone()),
    };
    let json = project.to_json_pretty().unwrap();
    let parsed = TerrainProjectDoc::from_json(&json).expect("project doc round-trip must pass");
    assert_eq!(project, parsed);

    // Invalid schema rejected with AE-TER-0002.
    let mut bad = project.clone();
    bad.schema = "aether.terrain.config.v99".into();
    assert!(bad
        .validate()
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-TER-0002"));

    // Verify ScatterInstance::to_gpu culling, impostor flag, and Pod byte size.
    let inst = ScatterInstance {
        stable_id: 99,
        species_index: 0,
        position: [100.0, 20.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.2, 1.0],
        wind_phase: 1.5,
        slope_deg: 5.0,
        impostor_enabled: true,
    };
    let lod = &scatter_rules.species[0].lod;
    let near = inst
        .to_gpu([90.0, 20.0, 0.0], lod)
        .expect("10m instance visible");
    assert_eq!(near.species_lod_flags[1], 0.0);
    assert_eq!(bytemuck::bytes_of(&near).len(), 64);

    let imp = inst
        .to_gpu([-150.0, 20.0, 0.0], lod)
        .expect("250m instance becomes impostor");
    assert_eq!(imp.species_lod_flags[1], 255.0);

    assert!(
        inst.to_gpu([-1200.0, 20.0, 0.0], lod).is_none(),
        "1300m instance must cull"
    );

    // Verify SpatialHashGrid query_aabb and nearest.
    let mut grid = SpatialHashGrid::new(5.0);
    grid.insert(1.0, 1.0, "a");
    grid.insert(10.0, 10.0, "b");
    grid.insert(12.0, 11.0, "c");
    let aabb = grid.query_aabb([8.0, 8.0], [15.0, 15.0]);
    assert_eq!(aabb.len(), 2);
    assert_eq!(*aabb[0].1, "b");
    assert_eq!(*aabb[1].1, "c");
    let (_, &nearest_item, dist) = grid.nearest(10.2, 10.1, 5.0).unwrap();
    assert_eq!(nearest_item, "b");
    assert!(dist < 0.3);
}
