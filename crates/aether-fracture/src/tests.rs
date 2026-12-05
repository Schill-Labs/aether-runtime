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
