use aether_vgeo::{
    BuildSettings, ClusterDag, ClusterId, Culling, DepthPyramid, Eye, GroupId, Hierarchy, Hit,
    Mesh, Occlusion, OcclusionQuery, PackedPage, PageId, Raster, StreamLayout, View,
};
use glam::{Mat4, Vec3, Vec4};
use std::collections::{BTreeMap, BTreeSet};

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
    let mut expected = indices.as_chunks::<3>().0.to_vec();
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

fn grid_dag() -> ClusterDag {
    let (positions, indices) = grid(14);
    ClusterDag::build(
        Mesh {
            positions: &positions,
            indices: &indices,
            materials: None,
        },
        BuildSettings {
            max_vertices: 16,
            max_triangles: 20,
            ..BuildSettings::default()
        },
    )
    .unwrap()
}

fn planar_projection(side: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(-0.8, -0.8, 0.5))
        * Mat4::from_scale(Vec3::new(1.6 / side, 1.6 / side, 1.0))
}

fn triangle_count(hierarchy: &Hierarchy, ids: &[ClusterId]) -> usize {
    ids.iter()
        .map(|id| usize::from(hierarchy.cluster(*id).unwrap().triangle_count))
        .sum()
}

fn verify_cut(hierarchy: &Hierarchy, cluster_ids: &[ClusterId]) {
    fn visit(hierarchy: &Hierarchy, id: GroupId, remaining: &mut BTreeSet<ClusterId>) {
        let group = hierarchy.group(id).unwrap();
        let selected = group
            .cluster_ids()
            .filter(|id| remaining.remove(id))
            .count();
        if selected == 0 {
            assert!(!group.children.is_empty(), "missing leaf");
            for &child in &group.children {
                visit(hierarchy, child, remaining);
            }
        } else {
            assert_eq!(selected, group.clusters.len(), "partial group selected");
        }
    }
    let mut remaining: BTreeSet<_> = cluster_ids.iter().copied().collect();
    assert_eq!(remaining.len(), cluster_ids.len());
    for &root in hierarchy.roots() {
        visit(hierarchy, root, &mut remaining);
    }
    assert!(
        remaining.is_empty(),
        "selected ancestors alongside refinements"
    );
}

#[test]
fn perspective_selection_responds_to_error_and_distance() {
    let dag = grid_dag();
    let h = dag.hierarchy();
    let center = Vec3::new(7.0, 7.0, 0.0);
    let view = |distance| {
        let eye = center + Vec3::Z * distance;
        let clip = glam::camera::rh::proj::directx::perspective(1.1, 1.0, 0.1, 50_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, center, Vec3::Y);
        View::new(clip, [1024, 1024], Eye::Perspective(eye), 1.0).unwrap()
    };
    let close = h.select(&view(26.0), Culling::default());
    let far = h.select(&view(20_000.0), Culling::default());
    verify_cut(h, &close.clusters);
    verify_cut(h, &far.clusters);
    assert_eq!(triangle_count(h, &close.clusters), 392);
    assert!(triangle_count(h, &far.clusters) < 250);
    assert_eq!(close, h.select(&view(26.0), Culling::default()));
}

#[test]
fn stream_round_trip_keeps_every_partial_cut_closed() {
    let dag = grid_dag();
    let budget = 432;
    let (cooked, pages) = dag.clone().into_pages(budget).unwrap();
    let (repeat, again) = grid_dag().into_pages(budget).unwrap();
    assert_eq!(pages, again);
    let index = cooked.encode_index();
    assert_eq!(index, repeat.encode_index());
    let layout = StreamLayout::decode_index(&index).unwrap();
    assert_eq!(layout, cooked);
    assert!(layout.page_count() > layout.root_pages().len());
    assert!(layout
        .root_pages()
        .iter()
        .enumerate()
        .all(|(i, id)| id.0 as usize == i));

    let clip = planar_projection(14.0);
    let view = View::new(clip, [103, 97], Eye::Orthographic(Vec3::Z), 0.0).unwrap();
    let h = layout.hierarchy();
    let mut resident = vec![false; pages.len()];
    let pending = layout.select(&view, Culling::default(), &resident).unwrap();
    assert!(!pending.ready && pending.clusters.is_empty());
    assert_eq!(pending.requests, layout.root_pages());

    let mut packed = BTreeMap::new();
    for (number, bytes) in pages.iter().enumerate() {
        let id = PageId(number as u32);
        assert_eq!(layout.page_size(id), Some(bytes.len()));
        assert!(bytes.len() <= budget);
        for cluster in layout.open_page(id, bytes).unwrap().clusters() {
            let expected = dag.cluster_mesh(cluster.id).unwrap();
            for (i, &source_id) in expected.vertex_ids.iter().enumerate() {
                let vertex = cluster.vertex(i as u8).unwrap();
                assert_eq!(vertex.source_id, source_id);
                assert_eq!(
                    vertex.position.to_array().map(f32::to_bits),
                    dag.positions()[source_id as usize]
                        .to_array()
                        .map(f32::to_bits)
                );
            }
            for (i, &tri) in expected.triangles.iter().enumerate() {
                assert_eq!(cluster.triangle(i as u8), Some(tri));
            }
            assert!(packed.insert(cluster.id, cluster).is_none());
        }
    }
    assert_eq!(packed.len(), h.clusters().len());

    let reference = h.select(&view, Culling::default());
    let rasterize = |clusters: &[ClusterId]| {
        let mut raster = Raster::new(103, 97).unwrap();
        for id in clusters {
            raster.draw_cluster(packed[id], clip).unwrap();
        }
        raster
            .samples()
            .iter()
            .map(|pixel| pixel.hit.is_some())
            .collect::<Vec<_>>()
    };
    let coverage = rasterize(&reference.clusters);
    assert!(coverage.iter().filter(|&&covered| covered).count() > 5_000);
    for id in pending.requests {
        resident[id.0 as usize] = true;
    }

    let leaf_ids: BTreeSet<_> = h
        .groups()
        .iter()
        .filter(|g| g.children.is_empty())
        .flat_map(|g| g.cluster_ids())
        .collect();
    let mut partial_cut = false;
    let first = layout.select(&view, Culling::default(), &resident).unwrap();
    assert!(triangle_count(h, &first.clusters) < triangle_count(h, &reference.clusters));
    for _ in 0..=pages.len() {
        let cut = layout.select(&view, Culling::default(), &resident).unwrap();
        assert!(cut.ready);
        assert!(cut
            .clusters
            .iter()
            .all(|id| resident[layout.cluster_page(*id).unwrap().0 as usize]));
        verify_cut(h, &cut.clusters);
        assert_eq!(
            rasterize(&cut.clusters),
            coverage,
            "coverage changed across a mixed cut"
        );
        partial_cut |= cut.clusters.iter().any(|id| leaf_ids.contains(id))
            && cut.clusters.iter().any(|id| !leaf_ids.contains(id));
        if let Some(request) = cut.requests.first() {
            assert!(!resident[request.0 as usize]);
            resident[request.0 as usize] = true;
        } else {
            assert_eq!(cut, reference);
            assert!(
                partial_cut,
                "fixture must exercise mixed coarse and fine geometry"
            );
            return;
        }
    }
    panic!("streaming made no progress");
}

#[test]
fn corrupt_pages_and_layouts_fail_at_the_boundary() {
    let dag = grid_dag();
    assert_eq!(
        dag.clone().into_pages(96).unwrap_err().info.code,
        "AE-VG-0003"
    );
    let (layout, pages) = dag.into_pages(432).unwrap();
    let page = &pages[0];
    for n in 0..page.len() {
        assert!(PackedPage::parse(&page[..n]).is_err());
    }
    for offset in [0, 4, 12, 20, 24, 28] {
        let mut damaged = page.clone();
        damaged[offset] ^= 0xff;
        assert!(PackedPage::parse(&damaged).is_err(), "bad word at {offset}");
    }
    let mut wrong_id = page.clone();
    wrong_id[8] ^= 1;
    assert!(PackedPage::parse(&wrong_id).is_ok());
    assert_eq!(
        layout
            .open_page(PageId(0), &wrong_id)
            .unwrap_err()
            .info
            .code,
        "AE-VG-0003"
    );
    assert!(layout.open_page(PageId(1), page).is_err());
    let offset = u32::from_le_bytes(page[20..24].try_into().unwrap()) as usize;
    let vertices = usize::from(page[offset + 28]);
    let mut broken_triangle = page.clone();
    broken_triangle[offset + 48 + vertices * 16] = 0xff;
    assert!(PackedPage::parse(&broken_triangle).is_err());

    let index = layout.encode_index();
    for n in [0, 4, 31, 32, index.len() - 1] {
        assert!(StreamLayout::decode_index(&index[..n]).is_err());
    }
    let groups = 32 + layout.hierarchy().clusters().len() * 52;
    let mut cycle = index.clone();
    let roots = groups + layout.hierarchy().groups().len() * 48;
    let children = roots + layout.hierarchy().roots().len() * 4;
    cycle[children..children + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(StreamLayout::decode_index(&cycle).is_err());
    let mut bad_bounds = index.clone();
    bad_bounds[groups + 16..groups + 20].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(StreamLayout::decode_index(&bad_bounds).is_err());
    let view = View::new(Mat4::IDENTITY, [10, 10], Eye::Orthographic(Vec3::Z), 0.0).unwrap();
    assert!(layout.select(&view, Culling::default(), &[]).is_err());
}

fn hit(id: u32) -> Hit {
    Hit {
        cluster: ClusterId(id),
        triangle: 0,
    }
}

fn draw_quad(raster: &mut Raster, depth: f32, right: f32) {
    let a = Vec4::new(-1.0, -1.0, depth, 1.0);
    let b = Vec4::new(right, -1.0, depth, 1.0);
    let c = Vec4::new(right, 1.0, depth, 1.0);
    let d = Vec4::new(-1.0, 1.0, depth, 1.0);
    raster.draw_triangle([a, b, c], hit(0)).unwrap();
    raster.draw_triangle([a, c, d], hit(1)).unwrap();
}

#[test]
fn raster_clips_depth_tests_and_owns_shared_edges_once() {
    let mut raster = Raster::new(9, 9).unwrap();
    let a = Vec4::new(-1.0, -1.0, 0.5, 1.0);
    let b = Vec4::new(1.0, -1.0, 0.5, 1.0);
    let c = Vec4::new(1.0, 1.0, 0.5, 1.0);
    let d = Vec4::new(-1.0, 1.0, 0.5, 1.0);
    raster.draw_triangle([a, b, c], hit(3)).unwrap();
    let mut other = Raster::new(9, 9).unwrap();
    other.draw_triangle([a, c, d], hit(4)).unwrap();
    for (one, two) in raster.samples().iter().zip(other.samples()) {
        assert_ne!(one.hit.is_some(), two.hit.is_some());
    }
    raster.draw_triangle([a, c, d], hit(4)).unwrap();
    let before = raster.clone();
    raster
        .draw_triangle([a, b, c].map(|p| Vec4::new(p.x, p.y, 1.1, p.w)), hit(1))
        .unwrap();
    raster
        .draw_triangle([a, b, c].map(|p| Vec4::new(p.x, p.y, 0.75, p.w)), hit(1))
        .unwrap();
    assert_eq!(raster, before);
    raster.draw_triangle([c, b, a], hit(1)).unwrap();
    assert!(raster
        .samples()
        .iter()
        .any(|p| p.hit == Some(hit(1)) && p.depth == 0.5));

    let mut clipped = Raster::new(9, 9).unwrap();
    clipped
        .draw_triangle([Vec4::new(-3.0, -1.0, -0.5, 1.0), b, c], hit(4))
        .unwrap();
    assert!(clipped.samples().iter().any(|p| p.hit.is_none()));
    assert!(clipped
        .samples()
        .iter()
        .any(|p| p.hit.is_some() && p.depth < 0.5));
    assert!(clipped.draw_triangle([a, b, Vec4::NAN], hit(0)).is_err());
    assert!(Raster::new(u32::MAX, u32::MAX).is_err());
}

#[test]
fn hierarchical_culling_and_hzb_remain_conservative() {
    let dag = grid_dag();
    let h = dag.hierarchy();
    let clip = planar_projection(14.0);
    let front = View::new(clip, [11, 7], Eye::Orthographic(Vec3::Z), 0.0).unwrap();
    let back = View::new(clip, [11, 7], Eye::Orthographic(-Vec3::Z), 0.0).unwrap();
    let outside = View::new(
        Mat4::from_translation(Vec3::new(4.0, 0.0, 0.0)) * clip,
        [11, 7],
        Eye::Orthographic(Vec3::Z),
        0.0,
    )
    .unwrap();
    let one_sided = Culling {
        backfaces: Some(&|_| true),
        hzb: None,
    };
    assert!(View::new(Mat4::ZERO, [11, 7], Eye::Orthographic(Vec3::Z), 0.0).is_err());
    assert!(!h.select(&front, one_sided).clusters.is_empty());
    let rejected = h.select(&back, one_sided);
    assert!(rejected.clusters.is_empty() && rejected.stats.cone_rejected > 0);
    assert!(!h.select(&back, Culling::default()).clusters.is_empty());
    let rejected = h.select(&outside, Culling::default());
    assert!(rejected.clusters.is_empty());
    assert_eq!(rejected.stats.bounds_tested, 1);
    assert_eq!(rejected.stats.frustum_rejected, 1);

    let mut raster = Raster::new(11, 7).unwrap();
    draw_quad(&mut raster, 0.25, 0.8);
    let odd = DepthPyramid::from_raster(&raster);
    assert!(!odd.occluded(OcclusionQuery {
        min_uv: [0.0; 2],
        max_uv: [1.0; 2],
        nearest_depth: 0.8
    }));
    assert!(odd.occluded(OcclusionQuery {
        min_uv: [0.2; 2],
        max_uv: [0.4; 2],
        nearest_depth: 0.8
    }));
    draw_quad(&mut raster, 0.25, 1.0);
    let full = DepthPyramid::from_raster(&raster);
    let hzb = Culling {
        hzb: Some(&full),
        backfaces: None,
    };
    let hidden = h.select(&front, hzb);
    assert!(hidden.clusters.is_empty() && hidden.stats.hzb_rejected == 1);
    let near_clip = Mat4::from_translation(Vec3::new(0.0, 0.0, -0.5)) * clip;
    let near = View::new(near_clip, [11, 7], Eye::Orthographic(Vec3::Z), 0.0).unwrap();
    assert!(!h.select(&near, hzb).clusters.is_empty());
}

fn surface(dag: &ClusterDag, ids: impl Iterator<Item = ClusterId>) -> Vec<[glam::DVec3; 3]> {
    ids.flat_map(|id| {
        let mesh = dag.cluster_mesh(id).unwrap();
        mesh.triangles.iter().map(|tri| {
            tri.map(|v| dag.positions()[mesh.vertex_ids[usize::from(v)] as usize].as_dvec3())
        })
    })
    .collect()
}

fn distance_to_face(p: glam::DVec3, [a, b, c]: [glam::DVec3; 3]) -> f64 {
    let n = (b - a).cross(c - a).normalize();
    let height = n.dot(p - a);
    let q = p - height * n;
    let edges = [(a, b), (b, c), (c, a)];
    if edges
        .iter()
        .all(|&(u, v)| (v - u).cross(q - u).dot(n) >= 0.0)
    {
        return height.abs();
    }
    edges
        .into_iter()
        .map(|(u, v)| {
            let edge = v - u;
            let t = (q - u).dot(edge) / edge.length_squared();
            p.distance(u + t.clamp(0.0, 1.0) * edge)
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn simplified_curved_patches_obey_their_error_bound_in_both_directions() {
    let (mut positions, indices) = grid(10);
    for p in &mut positions {
        p.z = (p.x * p.x + p.y * p.y + p.x * p.y) / 30.0;
    }
    let dag = ClusterDag::build(
        Mesh {
            positions: &positions,
            indices: &indices,
            materials: None,
        },
        BuildSettings {
            max_vertices: 20,
            max_triangles: 26,
            max_error: 3.0,
            ..BuildSettings::default()
        },
    )
    .unwrap();
    let h = dag.hierarchy();
    let mut checked = 0;
    for group in h.groups().iter().filter(|g| !g.children.is_empty()) {
        let mut pending = group.children.clone();
        let mut leaf_ids = Vec::new();
        while let Some(id) = pending.pop() {
            let child = h.group(id).unwrap();
            if child.children.is_empty() {
                leaf_ids.extend(child.cluster_ids());
            } else {
                pending.extend(child.children.iter().copied());
            }
        }
        let fine = surface(&dag, leaf_ids.into_iter());
        let coarse = surface(&dag, group.cluster_ids());
        assert!(coarse.len() < fine.len());
        assert!(group.error <= 3.0);
        for (from, to) in [(&fine, &coarse), (&coarse, &fine)] {
            for triangle in from {
                let [a, b, c] = *triangle;
                for p in [a, b, c, (a + b + c) / 3.0, a * 0.2 + b * 0.3 + c * 0.5] {
                    let nearest = to
                        .iter()
                        .map(|&face| distance_to_face(p, face))
                        .fold(f64::INFINITY, f64::min);
                    assert!(
                        nearest <= group.error + 1e-10,
                        "{nearest} exceeded {}",
                        group.error
                    );
                }
            }
        }
        checked += 1;
    }
    assert!(checked > 2, "fixture must simplify several patches");
}

#[test]
fn authored_seams_materials_and_open_boundaries_survive_coarsening() {
    let side = 12;
    let (mut positions, mut indices) = grid(side);
    let mut seam = BTreeMap::new();
    for y in 0..=side {
        let id = y * (side + 1) + side / 2;
        seam.insert(id, positions.len() as u32);
        positions.push(positions[id as usize]);
    }
    let right = |face: &[u32; 3]| face.iter().any(|v| v % (side + 1) > side / 2);
    let mut materials = Vec::new();
    for triangle in indices.as_chunks_mut::<3>().0 {
        let is_right = right(triangle);
        materials.push(u32::from(is_right));
        if is_right {
            for id in triangle {
                if let Some(&duplicate) = seam.get(id) {
                    *id = duplicate;
                }
            }
        }
    }
    let dag = ClusterDag::build(
        Mesh {
            positions: &positions,
            indices: &indices,
            materials: Some(&materials),
        },
        BuildSettings {
            max_vertices: 18,
            max_triangles: 24,
            ..BuildSettings::default()
        },
    )
    .unwrap();
    let h = dag.hierarchy();
    let mut edges = BTreeSet::new();
    let mut count = 0;
    for &root in h.roots() {
        for id in h.group(root).unwrap().cluster_ids() {
            let material = h.cluster(id).unwrap().material;
            let mesh = dag.cluster_mesh(id).unwrap();
            count += mesh.triangles.len();
            for face in &mesh.triangles {
                let [a, b, c] = face.map(|v| mesh.vertex_ids[usize::from(v)]);
                assert!([a, b, c].iter().all(|&id| {
                    if material == 0 {
                        positions[id as usize].x <= 6.0
                    } else {
                        positions[id as usize].x >= 6.0
                    }
                }));
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    edges.insert((material, a.min(b), a.max(b)));
                }
            }
        }
    }
    assert!(count < indices.len() / 3);
    for y in 0..side {
        let a = y * (side + 1) + side / 2;
        let b = a + side + 1;
        assert!(edges.contains(&(0, a, b)));
        assert!(edges.contains(&(1, seam[&a], seam[&b])));
        let left = y * (side + 1);
        assert!(edges.contains(&(0, left, left + side + 1)));
        let right = left + side;
        assert!(edges.contains(&(1, right, right + side + 1)));
    }
}

#[test]
fn nonmanifold_fans_and_irreducible_meshes_keep_their_faces() {
    let positions = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Vec3::NEG_Y];
    let indices = [0, 1, 2, 1, 0, 3, 0, 1, 4];
    let mesh = Mesh {
        positions: &positions,
        indices: &indices,
        materials: None,
    };
    let dag = ClusterDag::build(mesh, BuildSettings::default()).unwrap();
    assert!(dag
        .hierarchy()
        .groups()
        .iter()
        .all(|g| g.children.is_empty()));
    let repeated = [0, 1, 2, 2, 0, 1];
    assert_eq!(
        ClusterDag::build(
            Mesh {
                indices: &repeated,
                ..mesh
            },
            BuildSettings::default()
        )
        .unwrap_err()
        .info
        .code,
        "AE-VG-0001"
    );
    let positions = [Vec3::ZERO, Vec3::X, Vec3::NAN];
    assert_eq!(
        ClusterDag::build(
            Mesh {
                positions: &positions,
                indices: &[0, 1, 2],
                ..mesh
            },
            BuildSettings::default()
        )
        .unwrap_err()
        .info
        .code,
        "AE-VG-0001"
    );
}
