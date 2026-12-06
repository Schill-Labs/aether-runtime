use aether_gi::{DistanceKind, Mesh, MeshSdf, Ray};
use glam::Vec3;

const CUBE_INDICES: [[u32; 3]; 12] = [
    [0, 2, 3],
    [0, 3, 1],
    [4, 5, 7],
    [4, 7, 6],
    [0, 1, 5],
    [0, 5, 4],
    [2, 6, 7],
    [2, 7, 3],
    [0, 4, 6],
    [0, 6, 2],
    [1, 3, 7],
    [1, 7, 5],
];

fn cube_vertices() -> [Vec3; 8] {
    std::array::from_fn(|i| Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, (i >> 2) as f32))
}

#[test]
fn signed_cube_and_shared_edge_hit_are_repeatable() {
    let mesh = Mesh::new(&cube_vertices(), &CUBE_INDICES).unwrap();
    let sdf = MeshSdf::bake(&mesh, DistanceKind::Solid, 8).unwrap();
    let repeat = MeshSdf::bake(&mesh, DistanceKind::Solid, 8).unwrap();
    assert_eq!(sdf.values(), repeat.values());
    assert_eq!(sdf.sample(Vec3::splat(0.5)), Some(-0.5));
    assert_eq!(sdf.sample(Vec3::new(0.0, 0.5, 0.5)), Some(0.0));
    assert_eq!(sdf.sample(Vec3::new(2.0, 0.5, 0.5)), Some(1.0));
    let ray = Ray::new(Vec3::new(-1.0, 0.5, 0.5), Vec3::X, 0.0, 2.0).unwrap();
    let hit = mesh.trace(ray).unwrap();
    assert_eq!(hit.triangle, 8);
    assert_eq!(hit.distance, 1.0);
    assert_eq!(hit.normal, -Vec3::X);
}

#[test]
fn signed_scanline_counts_shared_edges_once_and_preserves_cavities() {
    let mut vertices = cube_vertices().to_vec();
    vertices.extend(cube_vertices().map(|v| v * 0.5 + Vec3::splat(0.25)));
    let mut indices = CUBE_INDICES.to_vec();
    indices.extend(CUBE_INDICES.map(|[a, b, c]| [a + 8, c + 8, b + 8]));
    let mesh = Mesh::new(&vertices, &indices).unwrap();
    let sdf = MeshSdf::bake(&mesh, DistanceKind::Solid, 16).unwrap();
    for z in [0.4375, 0.5, 0.5625] {
        assert_eq!(sdf.sample(Vec3::new(0.125, 0.5, z)), Some(-0.125));
        assert_eq!(sdf.sample(Vec3::new(0.375, 0.5, z)), Some(0.125));
        assert_eq!(sdf.sample(Vec3::new(0.875, 0.5, z)), Some(-0.125));
    }
    let flipped = indices
        .iter()
        .map(|&[a, b, c]| [a, c, b])
        .collect::<Vec<_>>();
    let inverted = Mesh::new(&vertices, &flipped).unwrap();
    assert_eq!(
        sdf.values(),
        MeshSdf::bake(&inverted, DistanceKind::Solid, 16)
            .unwrap()
            .values()
    );
}

#[test]
fn open_geometry_requires_unsigned_bake_and_bad_inputs_have_codes() {
    let vertices = [Vec3::ZERO, Vec3::X, Vec3::Y];
    assert_eq!(
        Mesh::new(&vertices, &[[0, 1, 3]]).unwrap_err().code.code,
        "AE-GI-0001"
    );
    assert!(Mesh::new(&vertices, &[[0, 1, 1]]).is_err());
    let mesh = Mesh::new(&vertices, &[[0, 1, 2]]).unwrap();
    assert!(MeshSdf::bake(&mesh, DistanceKind::Solid, 4).is_err());
    assert_eq!(
        MeshSdf::bake(&mesh, DistanceKind::Unsigned, 4)
            .unwrap()
            .sample(Vec3::new(0.25, 0.25, -0.25)),
        Some(0.25)
    );
    assert_eq!(
        MeshSdf::bake(&mesh, DistanceKind::Unsigned, usize::MAX)
            .unwrap_err()
            .code
            .code,
        "AE-GI-0002"
    );
    assert_eq!(
        Ray::new(Vec3::ZERO, Vec3::ZERO, 0.0, 1.0)
            .unwrap_err()
            .code
            .code,
        "AE-GI-0004"
    );
}

#[test]
fn signed_tetrahedron_matches_slanted_plane_distance() {
    let mesh = Mesh::new(
        &[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
        &[[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    )
    .unwrap();
    let sdf = MeshSdf::bake(&mesh, DistanceKind::Solid, 16).unwrap();
    assert_eq!(sdf.sample(Vec3::splat(0.125)), Some(-0.125));
    let outside = sdf.sample(Vec3::splat(0.5)).unwrap();
    assert!((outside - 0.5 / 3.0_f32.sqrt()).abs() < 1.0e-6);
    assert!(sdf.sample(Vec3::new(0.5, 0.25, 0.25)).unwrap().abs() < 1.0e-6);
}

#[test]
fn diagnostics_match_the_registered_catalog() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/diag/codes.json");
    let expected = aether_diag::catalog_pretty();
    assert_eq!(
        std::fs::read_to_string(path).unwrap().replace("\r\n", "\n"),
        expected
    );
}
