use aether_vgeo::{BuildSettings, ClusterDag, Mesh};
use glam::Vec3;
use std::collections::BTreeSet;

fn grid(side: u32) -> (Vec<Vec3>, Vec<u32>) {
    let positions = (0..=side)
        .flat_map(|y| (0..=side).map(move |x| Vec3::new(x as f32, y as f32, 0.0)))
        .collect();
    let mut indices = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let a = y * (side + 1) + x;
            let b = a + 1;
            let c = a + side + 1;
            indices.extend([a, b, c, b, c + 1, c]);
        }
    }
    (positions, indices)
}

#[test]
fn partition_and_group_are_deterministic_and_bounded() {
    let (positions, indices) = grid(14);
    let mesh = Mesh {
        positions: &positions,
        indices: &indices,
        materials: None,
    };
    let settings = BuildSettings {
        max_vertices: 16,
        max_triangles: 20,
        max_error: 4.0,
        ..BuildSettings::default()
    };
    let dag = ClusterDag::build(mesh, settings).unwrap();
    assert_eq!(dag, ClusterDag::build(mesh, settings).unwrap());
    let hierarchy = dag.hierarchy();
    let mut original = Vec::new();
    let mut descendants = BTreeSet::new();
    let mut shared_children = false;
    for (index, group) in hierarchy.groups().iter().enumerate() {
        assert!(group.error <= settings.max_error);
        for &child in &group.children {
            let meta = hierarchy.group(child).unwrap();
            assert!((child.0 as usize) < index && meta.error <= group.error);
            assert!(descendants.insert(child));
        }
        shared_children |= group.clusters.len() > 1 && group.children.len() > 1;
        for id in group.cluster_ids() {
            let cluster = dag.cluster_mesh(id).unwrap();
            assert!(cluster.vertex_ids.len() <= settings.max_vertices);
            assert!(cluster.triangles.len() <= settings.max_triangles);
            if group.children.is_empty() {
                original.extend(
                    cluster
                        .triangles
                        .iter()
                        .map(|tri| tri.map(|v| cluster.vertex_ids[v as usize])),
                );
            }
        }
    }
    assert!(
        shared_children,
        "fixture must exercise a many-to-many replacement"
    );
    assert_eq!(
        descendants.len() + hierarchy.roots().len(),
        hierarchy.groups().len()
    );
    let mut expected: Vec<_> = indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]])
        .collect();
    expected.sort_unstable();
    original.sort_unstable();
    assert_eq!(original, expected);
}

#[test]
fn invalid_input_and_zero_error_are_handled() {
    let (positions, indices) = grid(6);
    let mesh = Mesh {
        positions: &positions,
        indices: &indices,
        materials: None,
    };
    let settings = BuildSettings {
        max_error: 0.0,
        ..BuildSettings::default()
    };
    let dag = ClusterDag::build(mesh, settings).unwrap();
    assert!(dag
        .hierarchy()
        .groups()
        .iter()
        .all(|group| group.children.is_empty()));
    for indices in [&[][..], &[0, 1][..], &[0, 0, 1][..], &[0, 1, u32::MAX][..]] {
        let error = ClusterDag::build(Mesh { indices, ..mesh }, settings).unwrap_err();
        assert_eq!(error.info.code, "AE-VG-0001");
    }
    let error = ClusterDag::build(
        Mesh {
            materials: Some(&[1]),
            ..mesh
        },
        settings,
    )
    .unwrap_err();
    assert_eq!(error.info.code, "AE-VG-0001");
    let error = ClusterDag::build(
        mesh,
        BuildSettings {
            max_vertices: 2,
            ..settings
        },
    )
    .unwrap_err();
    assert_eq!(error.info.code, "AE-VG-0002");
}

#[test]
fn generated_diagnostic_catalog_matches() {
    assert_eq!(
        include_str!("../../../docs/diag/codes.json").replace("\r\n", "\n"),
        aether_diag::codes::catalog_pretty(),
    );
}
