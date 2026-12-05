use aether_gi::{DistanceKind, Mesh, MeshSdf, Ray};
use glam::Vec3;

fn cube() -> Mesh {
    let vertices = std::array::from_fn::<_, 8, _>(|i| {
        Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, (i >> 2) as f32)
    });
    Mesh::new(
        &vertices,
        &[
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
        ],
    )
    .unwrap()
}

#[test]
fn signed_cube_and_shared_edge_hit_are_repeatable() {
    let mesh = cube();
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
fn diagnostics_match_the_registered_catalog() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/diag/codes.json");
    let expected = aether_diag::catalog_pretty();
    assert_eq!(
        std::fs::read_to_string(path).unwrap().replace("\r\n", "\n"),
        expected
    );
}
