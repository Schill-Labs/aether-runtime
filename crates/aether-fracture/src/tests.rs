use super::*;

const INTERIOR: Interior = Interior {
    material: 17,
    uv_per_unit: 2.0,
};

fn plane(point: [f64; 3], normal: [f64; 3]) -> CutPlane {
    CutPlane { point, normal }
}

fn prism(points: &[[f64; 2]], ends: &[[usize; 3]], boundary: &[[usize; 2]]) -> Mesh {
    let n = points.len();
    let mut mesh = Mesh {
        positions: [0.0, 1.0]
            .into_iter()
            .flat_map(|z| points.iter().map(move |p| [p[0], p[1], z]))
            .collect(),
        triangles: Vec::new(),
    };
    let mut push = |indices: [usize; 3]| {
        mesh.triangles.push(Triangle {
            indices: indices.map(|i| i as u32),
            uv: indices.map(|i| {
                let [x, y, z] = mesh.positions[i];
                [x + 2.0 * z, y + 3.0 * z]
            }),
            material: 5,
            interior: false,
        });
    };
    for &[a, b, c] in ends {
        push([a, c, b]);
        push([a + n, b + n, c + n]);
    }
    for &[a, b] in boundary {
        push([a, b, b + n]);
        push([a, b + n, a + n]);
    }
    mesh
}

fn cube() -> Mesh {
    prism(
        &[[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        &[[0, 1, 2], [0, 2, 3]],
        &[[0, 1], [1, 2], [2, 3], [3, 0]],
    )
}

fn measure(pieces: &[Mesh], volume: f64) {
    for piece in pieces {
        piece.validate().unwrap();
    }
    let sum = pieces.iter().map(Mesh::signed_volume).sum::<f64>();
    assert!((sum - volume).abs() < 1e-8, "{sum} vs {volume}");
}

#[test]
fn planar_cut_preserves_surface_attributes_and_caps_both_sides() {
    let pieces = fracture_mesh(
        &cube(),
        Pattern::Planes(&[plane([0.25, 0., 0.], [2., 0., 0.])]),
        INTERIOR,
    )
    .unwrap();
    assert_eq!(pieces.len(), 2);
    measure(&pieces, 1.0);
    for (i, mesh) in pieces.iter().enumerate() {
        let mut area = 0.0;
        for face in &mesh.triangles {
            let [a, b, c] = face.indices.map(|id| mesh.point(id));
            if face.interior {
                assert_eq!(face.material, INTERIOR.material);
                assert_eq!(face.uv, [a, b, c].map(|p| [-2.0 * p.z, 2.0 * p.y]));
                assert!([a, b, c].iter().all(|p| p.x == 0.25));
                let cross = (b - a).cross(c - a);
                assert_eq!(cross.x.is_sign_positive(), i == 0);
                area += cross.length() / 2.0;
            } else {
                assert_eq!(face.material, 5);
                assert_eq!(
                    face.uv,
                    [a, b, c].map(|p| [p.x + 2.0 * p.z, p.y + 3.0 * p.z])
                );
            }
        }
        assert_eq!(area, 1.0);
    }
    assert!((pieces[0].signed_volume() - 0.25).abs() < 1e-12);
}

#[test]
fn hole_in_cut_section_stays_open() {
    let ring = prism(
        &[
            [0., 0.],
            [3., 0.],
            [3., 3.],
            [0., 3.],
            [1., 1.],
            [2., 1.],
            [2., 2.],
            [1., 2.],
        ],
        &[
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
        &[
            [0, 1],
            [1, 2],
            [2, 3],
            [3, 0],
            [5, 4],
            [6, 5],
            [7, 6],
            [4, 7],
        ],
    );
    let pieces = fracture_mesh(
        &ring,
        Pattern::Planes(&[plane([0., 0., 0.5], [0., 0., 1.])]),
        INTERIOR,
    )
    .unwrap();
    assert_eq!(pieces.len(), 2);
    measure(&pieces, 8.0);
    for piece in &pieces {
        assert!((piece.signed_volume() - 4.0).abs() < 1e-12);
    }
}

#[test]
fn enclosed_cavity_survives_cooking_before_and_through_its_boundary() {
    let mut hollow = cube();
    let mut cavity = cube();
    cavity
        .positions
        .iter_mut()
        .for_each(|p| *p = p.map(|v| v * 0.5 + 0.25));
    for face in &mut cavity.triangles {
        face.indices.swap(1, 2);
        face.indices = face.indices.map(|id| id + hollow.positions.len() as u32);
    }
    hollow.positions.extend(cavity.positions);
    hollow.triangles.extend(cavity.triangles);
    let asset = FractureAsset::cook(
        &hollow,
        Pattern::Planes(&[plane([0.125, 0., 0.], [1., 0., 0.])]),
        INTERIOR,
        1.0,
    )
    .unwrap();
    assert_eq!(asset.pieces().len(), 2);
    measure(asset.pieces(), 0.875);
    assert_eq!(
        FractureAsset::from_bytes(&asset.to_bytes().unwrap()).unwrap(),
        asset
    );
    let through = FractureAsset::cook(
        &hollow,
        Pattern::Planes(&[plane([0.5, 0., 0.], [1., 0., 0.])]),
        INTERIOR,
        1.0,
    )
    .unwrap();
    assert_eq!(through.pieces().len(), 2);
    measure(through.pieces(), 0.875);
    assert!((through.bonds()[0].area - 0.75).abs() < 1e-12);
}

#[test]
fn concave_mesh_splits_into_separate_connected_pieces() {
    let u = prism(
        &[
            [0., 0.],
            [3., 0.],
            [3., 3.],
            [2., 3.],
            [2., 1.],
            [1., 1.],
            [1., 3.],
            [0., 3.],
        ],
        &[
            [0, 1, 4],
            [0, 4, 5],
            [0, 5, 7],
            [5, 6, 7],
            [1, 2, 4],
            [2, 3, 4],
        ],
        &[
            [0, 1],
            [1, 2],
            [2, 3],
            [3, 4],
            [4, 5],
            [5, 6],
            [6, 7],
            [7, 0],
        ],
    );
    let pieces = fracture_mesh(
        &u,
        Pattern::Planes(&[plane([0., 2., 0.], [0., 1., 0.])]),
        INTERIOR,
    )
    .unwrap();
    assert_eq!(pieces.len(), 3);
    measure(&pieces, 7.0);
    assert!((pieces[0].signed_volume() - 5.0).abs() < 1e-12);
}

#[test]
fn tangent_duplicate_and_vertex_cuts() {
    let diagonal = plane([0., 0., 0.], [1., -1., 0.]);
    let result = fracture_mesh(
        &cube(),
        Pattern::Planes(&[diagonal, diagonal, plane([1., 0., 0.], [1., 0., 0.])]),
        INTERIOR,
    )
    .unwrap();
    assert_eq!(result.len(), 2);
    measure(&result, 1.0);
    assert_eq!(
        result,
        fracture_mesh(&cube(), Pattern::Planes(&[diagonal]), INTERIOR).unwrap()
    );
}

#[test]
fn voronoi_matches_bisectors_and_skips_empty_cells() {
    let sites = [
        [0.1, 0.5, 0.5],
        [0.4, 0.5, 0.5],
        [0.8, 0.5, 0.5],
        [10., 0.5, 0.5],
    ];
    let pieces = fracture_mesh(&cube(), Pattern::Voronoi(&sites), INTERIOR).unwrap();
    assert_eq!(pieces.len(), 3);
    measure(&pieces, 1.0);
    for (piece, volume) in pieces.iter().zip([0.25, 0.35, 0.4]) {
        assert!((piece.signed_volume() - volume).abs() < 1e-12);
    }
    assert_eq!(
        pieces,
        fracture_mesh(&cube(), Pattern::Voronoi(&sites), INTERIOR).unwrap()
    );
}

#[test]
fn rejects_invalid_mesh_and_settings() {
    let mut open = cube();
    open.triangles.pop();
    assert_eq!(open.validate().unwrap_err().code_info().code, MESH);
    let mut inward = cube();
    for triangle in &mut inward.triangles {
        triangle.indices.swap(1, 2);
    }
    assert_eq!(inward.validate().unwrap_err().code, MESH);
    let mut invalid = cube();
    invalid.triangles[0].indices[0] = 800;
    assert_eq!(invalid.validate().unwrap_err().code, MESH);
    let mut invalid = cube();
    invalid.triangles[0].uv[0][0] = f64::NAN;
    assert_eq!(invalid.validate().unwrap_err().code, MESH);
    for pattern in [
        Pattern::Voronoi(&[]),
        Pattern::Voronoi(&[[0.; 3]; 2]),
        Pattern::Planes(&[plane([0.; 3], [0.; 3])]),
    ] {
        assert_eq!(
            fracture_mesh(&cube(), pattern, INTERIOR).unwrap_err().code,
            SETTINGS
        );
    }
}

#[test]
fn diagnostic_catalog_matches_registry() {
    let generated = aether_diag::catalog_pretty();
    let checked_in = include_str!("../../../docs/diag/codes.json");
    assert_eq!(generated.lines().count(), checked_in.lines().count());
    for (actual, expected) in generated.lines().zip(checked_in.lines()) {
        assert_eq!(actual, expected);
    }
}

fn grid_asset() -> FractureAsset {
    let mut asset = FractureAsset::cook(
        &cube(),
        Pattern::Planes(&[
            plane([0.5, 0., 0.], [1., 0., 0.]),
            plane([0., 0.5, 0.], [0., 1., 0.]),
        ]),
        INTERIOR,
        4.0,
    )
    .unwrap();
    asset
        .set_hierarchy(Hierarchy {
            cluster_parents: vec![None, Some(0), Some(0)],
            piece_parents: vec![1, 1, 2, 2],
        })
        .unwrap();
    asset
}

#[test]
fn connection_graph_uses_shared_area_and_ignores_edge_contacts() {
    let asset = grid_asset();
    let expected = [[0, 1], [0, 2], [1, 3], [2, 3]];
    assert_eq!(
        asset
            .bonds()
            .iter()
            .map(|bond| bond.pieces)
            .collect::<Vec<_>>(),
        expected
    );
    for bond in asset.bonds() {
        assert!((bond.area - 0.5).abs() < 1e-12);
        assert!((bond.threshold - 2.0).abs() < 1e-12);
    }
    let sites = [[0.2, 0.5, 0.5], [0.5, 0.5, 0.5], [0.8, 0.5, 0.5]];
    let voronoi = FractureAsset::cook(&cube(), Pattern::Voronoi(&sites), INTERIOR, 1.0).unwrap();
    assert_eq!(
        voronoi
            .bonds()
            .iter()
            .map(|bond| bond.pieces)
            .collect::<Vec<_>>(),
        [[0, 1], [1, 2]]
    );
    assert!(voronoi
        .bonds()
        .iter()
        .all(|bond| (bond.area - 1.0).abs() < 1e-12));
}

#[test]
fn bond_damage_can_break_a_cycle_without_splitting_the_body() {
    let asset = grid_asset();
    let mut state = Destruction::new(&asset);
    let first = Strain::Bond { id: 1, amount: 2.0 };
    assert_eq!(
        state.apply_strain(&[first]).unwrap(),
        BreakReport {
            broken_bonds: vec![1],
            splits: vec![]
        }
    );
    assert_eq!(state.islands().len(), 1);
    assert!(!state.island(0).unwrap().is_debris());
    assert_eq!(
        state.apply_strain(&[first]).unwrap(),
        BreakReport::default()
    );
    let second = Strain::Bond { id: 2, amount: 2.0 };
    assert_eq!(
        state.apply_strain(&[second]).unwrap().splits,
        [Split {
            previous: 0,
            replacement: vec![0, 2]
        }]
    );
    assert_eq!(state.island(0).unwrap().pieces(), [0, 1]);
    assert_eq!(state.island(2).unwrap().pieces(), [2, 3]);
}

#[test]
fn cluster_loading_breaks_the_intended_level_and_validates_batches_atomically() {
    let asset = grid_asset();
    let mut state = Destruction::new(&asset);
    let parent = Strain::Cluster { id: 0, amount: 1.0 };
    assert_eq!(
        state
            .apply_strain(&[
                parent,
                Strain::Bond {
                    id: 99,
                    amount: 1.0
                }
            ])
            .unwrap_err()
            .code,
        SETTINGS
    );
    assert_eq!(state.bond_strain(1), Some(0.0));
    assert_eq!(
        state.apply_strain(&[parent]).unwrap(),
        BreakReport::default()
    );
    assert_eq!(state.bond_strain(1), Some(1.0));
    assert_eq!(state.bond_strain(0), Some(0.0));
    let report = state.apply_strain(&[parent]).unwrap();
    assert_eq!(report.broken_bonds, [1, 2]);
    assert_eq!(
        report.splits,
        [Split {
            previous: 0,
            replacement: vec![0, 2]
        }]
    );
    let report = state
        .apply_strain(&[Strain::Cluster { id: 1, amount: 2.0 }])
        .unwrap();
    assert_eq!(report.broken_bonds, [0]);
    assert_eq!(
        report.splits,
        [Split {
            previous: 0,
            replacement: vec![0, 1]
        }]
    );
    assert!(state.islands().all(Island::is_debris));
    assert_eq!(state.island(2).unwrap().pieces(), [2, 3]);
}

fn motion(island: usize, angular_speed: f64) -> Motion {
    Motion {
        island,
        linear_speed: 0.0,
        angular_speed,
    }
}

#[test]
fn debris_sleeps_wakes_and_expires_on_fixed_ticks() {
    let mut asset = grid_asset();
    asset
        .set_debris_policy(DebrisPolicy {
            sleep_quiet_ticks: 2,
            remove_asleep_ticks: Some(2),
            max_age_ticks: Some(5),
            ..DebrisPolicy::default()
        })
        .unwrap();
    let mut state = Destruction::new(&asset);
    state.advance(&[]).unwrap();
    assert_eq!(state.islands().len(), 1);
    state
        .apply_strain(&[Strain::Cluster { id: 0, amount: 2.0 }])
        .unwrap();
    assert_eq!(
        state
            .advance(&[motion(0, 0.0), motion(2, 0.0), motion(2, 0.0)])
            .unwrap_err()
            .code,
        SETTINGS
    );
    assert!(state
        .advance(&[motion(0, 0.0), motion(2, 0.0)])
        .unwrap()
        .is_empty());
    assert_eq!(
        state.advance(&[motion(2, 0.0), motion(0, 0.0)]).unwrap(),
        [DebrisEvent::Slept(0), DebrisEvent::Slept(2)]
    );
    assert!(state.island(0).unwrap().is_sleeping());
    assert_eq!(
        state.advance(&[motion(0, 2.0)]).unwrap(),
        [DebrisEvent::Woke(0), DebrisEvent::Removed(2)]
    );
    assert!(state.island(2).is_none());
    state.advance(&[motion(0, 0.0)]).unwrap();
    state
        .apply_strain(&[Strain::Cluster { id: 1, amount: 2.0 }])
        .unwrap();
    assert_eq!(
        state.advance(&[]).unwrap(),
        [DebrisEvent::Removed(0), DebrisEvent::Removed(1)]
    );
    assert_eq!(state.islands().len(), 0);
    assert_eq!(
        state
            .apply_strain(&[Strain::Cluster { id: 2, amount: 2.0 }])
            .unwrap(),
        BreakReport::default()
    );
}

#[test]
fn asset_round_trips_and_rejects_bad_records() {
    let mut asset = grid_asset();
    let bytes = asset.to_bytes().unwrap();
    let loaded = FractureAsset::from_bytes(&bytes).unwrap();
    assert_eq!(loaded, asset);
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    let bad_hierarchy = Hierarchy {
        cluster_parents: vec![None, Some(1)],
        piece_parents: vec![1; 4],
    };
    assert_eq!(
        asset.set_hierarchy(bad_hierarchy).unwrap_err().code,
        SETTINGS
    );
    assert_eq!(
        asset.set_bond_threshold(0, f64::INFINITY).unwrap_err().code,
        SETTINGS
    );
    assert_eq!(
        asset
            .set_debris_policy(DebrisPolicy {
                max_age_ticks: Some(0),
                ..DebrisPolicy::default()
            })
            .unwrap_err()
            .code,
        SETTINGS
    );
    assert_eq!(asset, loaded);

    let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (pointer, bad) in [
        ("/schema", serde_json::json!("aether.fracture.v2")),
        ("/pieces/0/triangles/0/indices/0", serde_json::json!(99999)),
        ("/bonds/0/pieces", serde_json::json!([0, 9])),
        ("/bonds/0/area", serde_json::json!(0.0)),
        ("/hierarchy/cluster_parents/1", serde_json::json!(2)),
        ("/debris/sleep_quiet_ticks", serde_json::json!(0)),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        let result = FractureAsset::from_bytes(&serde_json::to_vec(&invalid).unwrap());
        assert_eq!(result.unwrap_err().code, ASSET, "{pointer}");
    }
    assert_eq!(
        FractureAsset::from_bytes(&bytes[..bytes.len() - 1])
            .unwrap_err()
            .code,
        ASSET
    );
}

#[test]
fn seeded_voronoi_cook_and_destruction_replay_are_identical() {
    for seed in [1_u64, 42, 73, 251, 663, 991, 1201, 9001] {
        let mut rng = seed;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            f64::from((rng >> 32) as u32) / f64::from(u32::MAX)
        };
        let sites: Vec<_> = (0..12).map(|_| [next(), next(), next()]).collect();
        let bake = || {
            FractureAsset::cook(&cube(), Pattern::Voronoi(&sites), INTERIOR, 10.0)
                .unwrap_or_else(|error| panic!("seed {seed}: {error}"))
        };
        let asset = bake();
        let repeat = bake();
        assert_eq!(asset.pieces().len(), 12);
        measure(asset.pieces(), 1.0);
        let bytes = asset.to_bytes().unwrap();
        assert_eq!(bytes, repeat.to_bytes().unwrap());
        assert_eq!(asset, FractureAsset::from_bytes(&bytes).unwrap());
        for (piece, site) in asset.pieces().iter().zip(&sites) {
            let center = DVec3::from(*site);
            for &position in &piece.positions {
                let point = DVec3::from(position);
                let distance = point.distance_squared(center);
                assert!(sites
                    .iter()
                    .all(|other| distance <= point.distance_squared((*other).into()) + 1e-9));
            }
        }
        assert!(asset.bonds().len() > 12);
        for piece in 0..12 {
            assert!(asset
                .bonds()
                .iter()
                .any(|bond| bond.pieces.contains(&piece)));
        }
        let mut a = Destruction::new(&asset);
        let mut b = Destruction::new(&repeat);
        assert_eq!(a.islands().len(), 1);
        for amount in [0.3, 0.2, 0.1, 10.0] {
            let loads = [Strain::Cluster { id: 0, amount }];
            assert_eq!(
                a.apply_strain(&loads).unwrap(),
                b.apply_strain(&loads).unwrap()
            );
            assert!(a.islands().eq(b.islands()));
        }
        assert_eq!(a.islands().len(), 12);
    }
}
