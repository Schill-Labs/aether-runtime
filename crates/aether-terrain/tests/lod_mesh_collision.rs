use aether_terrain::*;

#[test]
fn cdlod_selection_is_strictly_monotonic_with_distance() {
    let spec = TerrainSpec {
        tile_resolution: 65,
        tile_size_m: 256.0,
        min_height_m: 0.0,
        max_height_m: 320.0,
        world_origin_xz: [0.0, 0.0],
    };
    let gen = ProceduralTerrainConfig::with_seed(4242);
    let hm = TiledHeightmap::generate_procedural(spec, 4, 4, &gen).unwrap();
    let tree = TerrainQuadtree::build(&hm, 16).unwrap();
    assert!(
        tree.max_lod >= 3,
        "4x4 tiles at 64 quads / 16 leaf should have >= 4 LOD levels"
    );

    let cfg = CdlodConfig {
        base_lod_range_m: 110.0,
        lod_distance_ratio: 2.0,
        morph_start_ratio: 0.66,
        lod_ranges_override: None,
        frustum: None,
    };

    let cameras = [
        [20.0, 80.0, 20.0],
        [512.0, 140.0, 512.0],
        [980.0, 220.0, 120.0],
        [-150.0, 60.0, 400.0],
    ];

    for cam in cameras {
        let sel = tree.select_patches(cam, &cfg);
        assert!(!sel.patches.is_empty());

        // Strict pairwise monotonicity: for any two selected patches, closer distance => finer or equal LOD.
        for (i, a) in sel.patches.iter().enumerate() {
            assert!((0.0..=1.0).contains(&a.morph_factor));
            for b in &sel.patches[(i + 1)..] {
                if a.distance_m + 1e-4 < b.distance_m {
                    assert!(
                        a.lod_level <= b.lod_level,
                        "LOD monotonicity violated for cam={cam:?}: patch A (d={}, lod={}) vs B (d={}, lod={})",
                        a.distance_m,
                        a.lod_level,
                        b.distance_m,
                        b.lod_level
                    );
                }
                if b.distance_m + 1e-4 < a.distance_m {
                    assert!(
                        b.lod_level <= a.lod_level,
                        "LOD monotonicity violated for cam={cam:?}: patch B (d={}, lod={}) vs A (d={}, lod={})",
                        b.distance_m,
                        b.lod_level,
                        a.distance_m,
                        a.lod_level
                    );
                }
            }
        }
    }

    // Moving camera closer to a fixed terrain point must never make that point's selected LOD coarser.
    let target_x = 128.0;
    let target_z = 128.0;
    let target_y = f64::from(hm.sample_height(target_x, target_z, SampleMode::Bilinear));
    let mut prev_lod = u32::MAX;
    for dist in [900.0f64, 600.0, 350.0, 180.0, 75.0, 10.0] {
        let cam = [target_x + dist, target_y + 20.0, target_z];
        let sel = tree.select_patches(cam, &cfg);
        let covering = sel
            .patches
            .iter()
            .find(|p| {
                target_x >= p.aabb_min[0] - 1e-4
                    && target_x <= p.aabb_max[0] + 1e-4
                    && target_z >= p.aabb_min[2] - 1e-4
                    && target_z <= p.aabb_max[2] + 1e-4
            })
            .expect("target point must be covered by a selected patch");
        assert!(
            covering.lod_level <= prev_lod,
            "approaching target increased LOD from {prev_lod} to {} at dist={dist}",
            covering.lod_level
        );
        prev_lod = covering.lod_level;
    }
    assert_eq!(prev_lod, 0, "camera right above target must select LOD 0");
}

#[test]
fn cdlod_morph_deltas_snap_odd_vertices_to_coarse_edges_and_skirts_are_valid() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 200.0,
        world_origin_xz: [0.0, 0.0],
    };
    let gen = ProceduralTerrainConfig::with_seed(1010);
    let hm = TiledHeightmap::generate_procedural(spec, 2, 2, &gen).unwrap();
    let splat_rules = SplatRuleSet::default_alpine_forest();
    let splat = SplatMap::generate_auto(&hm, &splat_rules, 1010).unwrap();
    let tree = TerrainQuadtree::build(&hm, 16).unwrap();

    let sel = tree.select_patches([16.0, 60.0, 16.0], &CdlodConfig::default());
    let skirts = SkirtConfig {
        enabled: true,
        base_depth_m: 2.0,
        scale_with_lod: true,
    };
    let batch = build_selection_meshes(&hm, Some(&splat), &sel, skirts);
    assert_eq!(batch.patches.len(), sel.patches.len());
    assert!(batch.total_triangles > 0);
    assert!(batch.skirt_triangles > 0);

    for mesh in &batch.patches {
        // Verify Pod zero-copy byte slice works cleanly.
        let bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
        assert_eq!(
            bytes.len(),
            mesh.vertices.len() * std::mem::size_of::<TerrainVertex>()
        );

        // All indices must be valid vertex indices.
        for &idx in &mesh.indices {
            assert!((idx as usize) < mesh.vertices.len());
        }

        // Verify exact CDLOD geomorphing at morph_factor = 1.0 on the base grid.
        let morphed = mesh.apply_morph_cpu(1.0);
        let side = (mesh.patch_quads + 1) as usize;
        for iz in 0..side {
            for ix in 0..side {
                let vi = iz * side + ix;
                match (ix & 1, iz & 1) {
                    (0, 0) => {
                        assert_eq!(mesh.vertices[vi].morph_delta, [0.0, 0.0, 0.0]);
                    }
                    (1, 0) => {
                        let expected_y = 0.5
                            * (morphed[iz * side + (ix - 1)][1] + morphed[iz * side + (ix + 1)][1]);
                        assert!(
                            (morphed[vi][1] - expected_y).abs() < 1e-4,
                            "odd-X vertex did not morph onto coarse edge"
                        );
                    }
                    (0, 1) => {
                        let expected_y = 0.5
                            * (morphed[(iz - 1) * side + ix][1] + morphed[(iz + 1) * side + ix][1]);
                        assert!(
                            (morphed[vi][1] - expected_y).abs() < 1e-4,
                            "odd-Z vertex did not morph onto coarse edge"
                        );
                    }
                    (1, 1) => {
                        let expected_y = 0.5
                            * (morphed[(iz - 1) * side + (ix - 1)][1]
                                + morphed[(iz + 1) * side + (ix + 1)][1]);
                        assert!(
                            (morphed[vi][1] - expected_y).abs() < 1e-4,
                            "odd-XZ center vertex did not morph onto coarse diagonal"
                        );
                    }
                    _ => unreachable!(),
                }
            }
        }

        // Skirt vertices drop strictly below top edges by depth_for_lod.
        let expected_drop = skirts.depth_for_lod(mesh.lod_level);
        assert_eq!(mesh.skirt_vertex_count, 4 * side as u32);
        let first_skirt = mesh.base_vertex_count as usize;
        for ix in 0..side {
            let top_y = mesh.vertices[ix].position[1];
            let bot_y = mesh.vertices[first_skirt + ix].position[1];
            assert!((top_y - bot_y - expected_drop).abs() < 1e-4);
        }
    }
}

#[test]
fn frustum_culling_and_geoclipmap_ring_snapping() {
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 128.0,
        min_height_m: 0.0,
        max_height_m: 150.0,
        world_origin_xz: [0.0, 0.0],
    };
    let hm =
        TiledHeightmap::generate_procedural(spec, 4, 4, &ProceduralTerrainConfig::with_seed(7))
            .unwrap();
    let tree = TerrainQuadtree::build(&hm, 16).unwrap();

    let unculled = tree.select_patches([256.0, 100.0, 256.0], &CdlodConfig::default());
    // Single plane culling everything with x < 256.0 (other 5 planes wide open).
    let frustum = FrustumPlanes {
        planes: [
            [1.0, 0.0, 0.0, -256.0],
            [-1.0, 0.0, 0.0, 1e6],
            [0.0, 1.0, 0.0, 1e6],
            [0.0, -1.0, 0.0, 1e6],
            [0.0, 0.0, 1.0, 1e6],
            [0.0, 0.0, -1.0, 1e6],
        ],
    };
    let culled = tree.select_patches(
        [256.0, 100.0, 256.0],
        &CdlodConfig {
            frustum: Some(frustum),
            ..Default::default()
        },
    );
    assert!(culled.patches.len() < unculled.patches.len());
    for p in &culled.patches {
        assert!(p.aabb_max[0] >= 256.0 - 1e-4);
    }

    // Geoclipmaps: concentric nesting and snap stability (no vertex swimming on tiny camera move).
    let cm_cfg = ClipmapConfig {
        levels: 4,
        grid_quads: 32,
        transition_fraction: 0.15,
    };
    let cm_a = cm_cfg.select([100.1, 50.0, 200.2], &hm);
    let cm_b = cm_cfg.select([101.0, 50.0, 200.9], &hm);
    assert_eq!(cm_a.rings.len(), 4);
    assert!(cm_a.rings[0].inner_hole_bounds_xz.is_none());
    for i in 1..4 {
        assert_eq!(
            cm_a.rings[i].inner_hole_bounds_xz,
            Some(cm_a.rings[i - 1].outer_bounds_xz)
        );
        assert!(cm_a.rings[i].cell_size_m == cm_a.rings[i - 1].cell_size_m * 2.0);
    }
    // Cell size is 4m -> snap quantum for level 0 is 8m, so 100.1 and 101.0 snap identically!
    assert_eq!(cm_a.rings[0].origin_xz, cm_b.rings[0].origin_xz);
}

#[test]
fn collision_height_raycast_sphere_and_physics_export() {
    // Exact tilted plane y = 10 + 0.5 * x across 2x1 tiles.
    let spec = TerrainSpec {
        tile_resolution: 33,
        tile_size_m: 64.0,
        min_height_m: 0.0,
        max_height_m: 100.0,
        world_origin_xz: [0.0, 0.0],
    };
    let mut hm = TiledHeightmap::new_flat(spec, 2, 1, 0.0).unwrap();
    for tx in 0..2 {
        let coord = TileCoord::new(tx, 0);
        for iz in 0..spec.tile_resolution {
            for ix in 0..spec.tile_resolution {
                let [wx, _] = spec.sample_world_xz(coord, ix, iz);
                let h = 10.0 + 0.5 * (wx as f32);
                hm.tiles
                    .get_mut(&coord)
                    .unwrap()
                    .set_u16(ix, iz, spec.height_to_u16(h));
            }
        }
    }
    let col = TerrainCollider::new(&hm);

    // 1. Exact height_at inside both tiles and None outside.
    assert!(col.height_at(-1.0, 10.0).is_none());
    let h_tile0 = col.height_at(21.25, 13.75).unwrap();
    assert!((h_tile0 - (10.0 + 0.5 * 21.25)).abs() < 0.01);
    let h_tile1 = col.height_at(95.5, 42.1).unwrap();
    assert!((h_tile1 - (10.0 + 0.5 * 95.5)).abs() < 0.01);

    // 2. Vertical downward raycast hits exact plane.
    let hit_v = col
        .raycast([40.0, 80.0, 20.0], [0.0, -1.0, 0.0], 200.0)
        .unwrap();
    assert!((hit_v.point[1] - 30.0).abs() < 0.02);
    assert!((hit_v.distance - 50.0).abs() < 0.02);

    // 3. Diagonal cross-tile raycast from tile 0 into tile 1:
    // Ray origin (10, 60, 20), dir (1, -0.5, 0) normalized -> y(t_u) = 60 - 0.5*t_u, x = 10 + t_u.
    // Intersects y = 10 + 0.5*x => 60 - 0.5*t_u = 10 + 0.5*(10 + t_u) => 45 = t_u => x = 55, y = 37.5.
    // Let's cross tile border at x=64: origin (30, 80, 20) -> 80 - 0.5*t_u = 10 + 0.5*(30 + t_u) => 55 = t_u => x = 85 (tile 1!), y = 52.5.
    let hit_d = col
        .raycast([30.0, 80.0, 20.0], [1.0, -0.5, 0.0], 300.0)
        .expect("diagonal cross-tile ray must hit");
    assert_eq!(hit_d.tile, TileCoord::new(1, 0));
    assert!((hit_d.point[0] - 85.0).abs() < 0.05);
    assert!((hit_d.point[1] - 52.5).abs() < 0.05);

    // 4. Skyward ray misses.
    assert!(col
        .raycast([40.0, 80.0, 20.0], [0.0, 1.0, 0.0], 200.0)
        .is_none());

    // 5. AABB overlap & sphere contact.
    assert!(!col.aabb_overlaps_terrain([20.0, 50.0, 20.0], [22.0, 55.0, 22.0]));
    assert!(col.aabb_overlaps_terrain([20.0, 15.0, 20.0], [22.0, 25.0, 22.0]));

    let ground_y = f64::from(col.height_at(40.0, 30.0).unwrap());
    assert!(col
        .sphere_contact([40.0, ground_y + 5.0, 30.0], 1.0)
        .is_none());
    let contact = col
        .sphere_contact([40.0, ground_y + 0.4, 30.0], 1.0)
        .expect("sphere penetrating surface must report contact");
    assert!(contact.depth > 0.4 && contact.depth < 1.0);
    assert!(contact.normal[1] > 0.7);

    // 6. Physics heightfield export.
    let phys = col
        .extract_physics_heightfield(TileCoord::new(1, 0))
        .unwrap();
    assert_eq!((phys.nrows, phys.ncols), (33, 33));
    assert_eq!(phys.heights.len(), 33 * 33);
    assert_eq!(phys.center_xz, [96.0, 32.0]);
    assert_eq!(phys.scale, [64.0, 1.0, 64.0]);
}
