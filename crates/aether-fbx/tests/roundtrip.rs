#[path = "common/write.rs"]
mod write;

use glam::{EulerRot, Quat};
use write::*;

use aether_fbx::{parse, FbxError, FbxSample};

const TICK: i64 = 46_186_158_000 / 30;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-4
}

fn near3(a: [f32; 3], b: [f32; 3]) -> bool {
    near(a[0], b[0]) && near(a[1], b[1]) && near(a[2], b[2])
}

fn quat_near(a: [f32; 4], b: [f32; 4]) -> bool {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    dot.abs() > 0.999
}

fn quat_euler(order: EulerRot, deg: [f32; 3]) -> [f32; 4] {
    let q = Quat::from_euler(
        order,
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    );
    [q.x, q.y, q.z, q.w]
}

fn cube(version: u32, compress: bool) -> Vec<u8> {
    let verts: Vec<f64> = [
        [-50.0, -50.0, -50.0],
        [50.0, -50.0, -50.0],
        [50.0, 50.0, -50.0],
        [-50.0, 50.0, -50.0],
        [-50.0, -50.0, 50.0],
        [50.0, -50.0, 50.0],
        [50.0, 50.0, 50.0],
        [-50.0, 50.0, 50.0],
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut polys = Vec::new();
    let faces = [
        [0, 1, 2, 3],
        [4, 7, 6, 5],
        [0, 4, 5, 1],
        [3, 2, 6, 7],
        [0, 3, 7, 4],
        [1, 5, 6, 2],
    ];
    let normals_xyz = [
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
    ];
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut tangents = Vec::new();
    for (face, normal) in faces.iter().zip(normals_xyz) {
        for (k, index) in face.iter().enumerate() {
            let stored = if k == 3 { !index } else { *index };
            polys.push(stored);
        }
        for _ in 0..4 {
            normals.extend_from_slice(&normal);
            tangents.extend_from_slice(&[1.0, 0.0, 0.0]);
        }
        uvs.extend_from_slice(&[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
    }
    let geometry = obj(
        "Geometry",
        1,
        "CubeGeo",
        "Mesh",
        vec![
            array_node("Vertices", Prop::F64s(verts, compress)),
            array_node("PolygonVertexIndex", Prop::I32s(polys, compress)),
            n(
                "LayerElementNormal",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("Normals", Prop::F64s(normals, compress)),
                ],
            ),
            n(
                "LayerElementUV",
                vec![],
                vec![
                    string_node("Name", "UVMap"),
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("UV", Prop::F64s(uvs, false)),
                ],
            ),
            n(
                "LayerElementTangent",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("Tangents", Prop::F64s(tangents, false)),
                ],
            ),
            n(
                "LayerElementMaterial",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygon"),
                    string_node("ReferenceInformationType", "IndexToDirect"),
                    array_node("Materials", Prop::I32s(vec![0, 0, 0, 1, 1, 1], false)),
                ],
            ),
        ],
    );
    let cube_model = obj("Model", 2, "Cube", "Mesh", vec![]);
    let pre = obj(
        "Model",
        6,
        "Pre",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("PreRotation", "Vector3D", [0.0, 90.0, 0.0])],
        )],
    );
    let pivot = obj(
        "Model",
        7,
        "Pivot",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![
                p3("RotationPivot", "Vector3D", [100.0, 0.0, 0.0]),
                p3("Lcl Rotation", "Lcl Rotation", [0.0, 0.0, 180.0]),
            ],
        )],
    );
    let order = obj(
        "Model",
        8,
        "Order",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![
                pi("RotationOrder", 5),
                p3("Lcl Rotation", "Lcl Rotation", [90.0, 90.0, 0.0]),
            ],
        )],
    );
    let phong = obj(
        "Material",
        3,
        "Gold",
        "",
        vec![
            string_node("ShadingModel", "Phong"),
            n(
                "Properties70",
                vec![],
                vec![
                    p3("DiffuseColor", "Color", [0.2, 0.4, 0.6]),
                    p1("ShininessExponent", "Number", 48.0),
                ],
            ),
        ],
    );
    let lambert = obj(
        "Material",
        4,
        "Flat",
        "",
        vec![
            string_node("ShadingModel", "Lambert"),
            n(
                "Properties70",
                vec![],
                vec![p3("DiffuseColor", "Color", [1.0, 0.0, 0.0])],
            ),
        ],
    );
    let texture = obj(
        "Texture",
        5,
        "Albedo",
        "",
        vec![
            string_node("FileName", "/abs/cube.png"),
            string_node("RelativeFilename", "textures/cube.png"),
        ],
    );
    let extra = n(
        "Extra",
        vec![
            Prop::I16(7),
            Prop::Bool(true),
            Prop::I32(-3),
            Prop::F32(1.5),
            Prop::F64(2.5),
            Prop::I64(-9),
            Prop::Bytes(b"raw".to_vec()),
            Prop::F32s(vec![1.0, 2.0], false),
            Prop::Bools(vec![true, false, true], true),
        ],
        vec![],
    );
    write_fbx(
        version,
        &[
            settings(1.0, 1, 1),
            extra,
            n(
                "Objects",
                vec![],
                vec![
                    geometry, cube_model, pre, pivot, order, phong, lambert, texture,
                ],
            ),
            n(
                "Connections",
                vec![],
                vec![oo(1, 2), oo(3, 2), oo(4, 2), op(5, 3, "DiffuseColor")],
            ),
        ],
    )
}

fn assert_cube(bytes: &[u8]) {
    let scene = parse(bytes).expect("cube");
    assert!(scene.notes.iter().any(|n| n == "fbx_unit_cm_to_m"));
    let geo = scene
        .geometries
        .iter()
        .find(|g| g.name == "CubeGeo")
        .expect("geo");
    assert_eq!(geo.indices.len(), 36);
    assert_eq!(geo.positions.len(), 24);
    assert!(geo.positions.iter().any(|p| near3(*p, [-0.5, -0.5, -0.5])));
    assert!(geo
        .positions
        .iter()
        .all(|p| p.iter().all(|c| c.abs() <= 0.5 + 1e-4)));
    assert!(geo.normals.iter().any(|n| near3(*n, [0.0, 1.0, 0.0])));
    assert_eq!(geo.polygon_materials, vec![0, 0, 0, 1, 1, 1]);
    assert_eq!(
        geo.triangle_materials.iter().filter(|m| **m == 1).count(),
        6
    );
    assert_eq!(geo.uv_sets.len(), 1);
    assert_eq!(geo.uv_sets[0].name, "UVMap");
    assert!(geo.uv_sets[0].coords.contains(&[0.0, 0.0]));
    assert!(geo.uv_sets[0].coords.contains(&[1.0, 1.0]));
    assert!(near3(
        [geo.tangents[0][0], geo.tangents[0][1], geo.tangents[0][2]],
        [1.0, 0.0, 0.0]
    ));
    assert!(near(geo.tangents[0][3], 1.0));
    let gold = scene.materials.iter().find(|m| m.name == "Gold").unwrap();
    assert_eq!(gold.shading, "Phong");
    assert!(near3(gold.base_color, [0.2, 0.4, 0.6]));
    assert!(near(gold.roughness, 0.2));
    assert!(near(gold.metallic, 0.0));
    assert_eq!(gold.diffuse_texture.as_deref(), Some("textures/cube.png"));
    let flat = scene.materials.iter().find(|m| m.name == "Flat").unwrap();
    assert_eq!(flat.shading, "Lambert");
    assert!(near(flat.roughness, 1.0));
    assert!(near(flat.metallic, 0.0));
    assert!(near3(flat.base_color, [1.0, 0.0, 0.0]));
    let cube = scene.nodes.iter().find(|n| n.name == "Cube").unwrap();
    assert_eq!(cube.material_ids, vec![3, 4]);
    assert_eq!(cube.geometry_id, Some(1));
    let pre = scene.nodes.iter().find(|n| n.name == "Pre").unwrap();
    assert!(near3(pre.pre_rotation_deg, [0.0, 90.0, 0.0]));
    assert!(quat_near(
        pre.rotation,
        quat_euler(EulerRot::XYZ, [0.0, 90.0, 0.0])
    ));
    let pivot = scene.nodes.iter().find(|n| n.name == "Pivot").unwrap();
    assert!(near3(pivot.rotation_pivot, [1.0, 0.0, 0.0]));
    assert!(near3(pivot.translation, [2.0, 0.0, 0.0]));
    assert!(quat_near(
        pivot.rotation,
        quat_euler(EulerRot::XYZ, [0.0, 0.0, 180.0])
    ));
    let order = scene.nodes.iter().find(|n| n.name == "Order").unwrap();
    assert_eq!(order.rotation_order, 5);
    assert!(quat_near(
        order.rotation,
        quat_euler(EulerRot::ZYX, [90.0, 90.0, 0.0])
    ));
    assert!(!quat_near(
        order.rotation,
        quat_euler(EulerRot::XYZ, [90.0, 90.0, 0.0])
    ));
}

#[test]
fn cube_74_uncompressed_and_75_compressed_match() {
    let a = cube(7400, false);
    let b = cube(7500, true);
    assert_cube(&a);
    assert_cube(&b);
    let pa = parse(&a).unwrap();
    let pb = parse(&b).unwrap();
    let ga = pa.geometries.iter().find(|g| g.name == "CubeGeo").unwrap();
    let gb = pb.geometries.iter().find(|g| g.name == "CubeGeo").unwrap();
    for (u, v) in ga.positions.iter().zip(gb.positions.iter()) {
        assert!(near3(*u, *v));
    }
}

#[test]
fn versions_7100_through_7700_parse() {
    for version in [7100, 7200, 7300, 7400, 7500, 7600, 7700] {
        let bytes = write_fbx(version, &[settings(100.0, 1, 1)]);
        let scene = parse(&bytes).unwrap_or_else(|e| panic!("version {version}: {e}"));
        assert_eq!(scene.version, version);
        assert!(scene.geometries.is_empty());
        assert!((scene.meters_per_unit - 1.0).abs() < 1e-6);
    }
}

#[test]
fn skinned_chain_and_clip() {
    let verts = vec![0.0, 0.0, 0.0, 0.0, 50.0, 0.0, 0.0, 150.0, 0.0];
    let geo = obj(
        "Geometry",
        1,
        "Chain",
        "Mesh",
        vec![
            array_node("Vertices", Prop::F64s(verts, false)),
            array_node("PolygonVertexIndex", Prop::I32s(vec![0, 1, !2], false)),
        ],
    );
    let mesh = obj("Model", 2, "Mesh", "Mesh", vec![]);
    let root = obj("Model", 10, "Root", "LimbNode", vec![]);
    let mid = obj(
        "Model",
        11,
        "Mid",
        "LimbNode",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("Lcl Translation", "Lcl Translation", [0.0, 100.0, 0.0])],
        )],
    );
    let tip = obj(
        "Model",
        12,
        "Tip",
        "LimbNode",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("Lcl Translation", "Lcl Translation", [0.0, 100.0, 0.0])],
        )],
    );
    let skin = obj("Deformer", 20, "Skin", "Skin", vec![]);
    let cluster = |id, indexes: Vec<i32>, weights: Vec<f64>| {
        obj(
            "Deformer",
            id,
            "Cluster",
            "Cluster",
            vec![
                array_node("Indexes", Prop::I32s(indexes, false)),
                array_node("Weights", Prop::F64s(weights, true)),
            ],
        )
    };
    let mut times = Vec::new();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut zs = Vec::new();
    for frame in 0..10 {
        times.push(frame * TICK);
        xs.push(frame as f32 * 10.0);
        ys.push(100.0);
        zs.push(0.0);
    }
    let curve = |id, values: Vec<f32>| {
        obj(
            "AnimationCurve",
            id,
            "Curve",
            "",
            vec![
                array_node("KeyTime", Prop::I64s(times.clone(), false)),
                array_node("KeyValueFloat", Prop::F32s(values, false)),
            ],
        )
    };
    let stack = obj(
        "AnimationStack",
        30,
        "Walk",
        "",
        vec![n(
            "Properties70",
            vec![],
            vec![pl("LocalStart", 0), pl("LocalStop", 9 * TICK)],
        )],
    );
    let layer = obj("AnimationLayer", 31, "Base", "", vec![]);
    let cnode = obj("AnimationCurveNode", 32, "T", "", vec![]);
    let bytes = write_fbx(
        7400,
        &[
            settings(1.0, 1, 1),
            n(
                "Objects",
                vec![],
                vec![
                    geo,
                    mesh,
                    root,
                    mid,
                    tip,
                    skin,
                    cluster(21, vec![0, 1], vec![1.0, 2.0]),
                    cluster(22, vec![1], vec![2.0]),
                    cluster(23, vec![2], vec![1.0]),
                    stack,
                    layer,
                    cnode,
                    curve(33, xs),
                    curve(34, ys),
                    curve(35, zs),
                ],
            ),
            n(
                "Connections",
                vec![],
                vec![
                    oo(1, 2),
                    oo(11, 10),
                    oo(12, 11),
                    oo(20, 1),
                    oo(21, 20),
                    oo(22, 20),
                    oo(23, 20),
                    oo(10, 21),
                    oo(11, 22),
                    oo(12, 23),
                    oo(31, 30),
                    oo(32, 31),
                    op(32, 11, "Lcl Translation"),
                    op(33, 32, "d|X"),
                    op(34, 32, "d|Y"),
                    op(35, 32, "d|Z"),
                ],
            ),
        ],
    );
    let scene = parse(&bytes).expect("skin");
    let geo = &scene.geometries[0];
    assert!(near3(geo.positions[0], [0.0, 0.0, 0.0]));
    assert!(near3(geo.positions[1], [0.0, 0.5, 0.0]));
    assert!(near3(geo.positions[2], [0.0, 1.5, 0.0]));
    assert_eq!(geo.skin_joints.len(), 3);
    assert!(near(geo.skin_weights[0][0], 1.0));
    assert_eq!(geo.skin_joints[0][0], 0);
    assert!(near(geo.skin_weights[1][0], 0.5));
    assert!(near(geo.skin_weights[1][1], 0.5));
    assert_eq!(geo.skin_joints[1][0], 0);
    assert_eq!(geo.skin_joints[1][1], 1);
    assert_eq!(geo.skin_joints[2][0], 2);
    assert!(near(geo.skin_weights[2][0], 1.0));
    assert_eq!(scene.joints.len(), 3);
    assert_eq!(scene.joints[0].name, "Root");
    assert_eq!(scene.joints[0].parent, None);
    assert_eq!(scene.joints[1].name, "Mid");
    assert_eq!(scene.joints[1].parent, Some(0));
    assert!(near3(scene.joints[1].translation, [0.0, 1.0, 0.0]));
    assert_eq!(scene.joints[2].parent, Some(1));
    assert!(near3(scene.joints[2].translation, [0.0, 1.0, 0.0]));
    assert!(near(scene.joints[1].inverse_bind[3][1], -1.0));
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.skins[0].clusters.len(), 3);
    assert_eq!(scene.skins[0].clusters[0].bone_id, 10);
    let clip = &scene.clips[0];
    assert_eq!(clip.name, "Walk");
    assert!(near(clip.duration, 0.3));
    let FbxSample::Translation(values) = &clip.channels[0].values else {
        panic!("translation channel");
    };
    assert_eq!(values.len(), 10);
    assert!(near3(values[0], [0.0, 1.0, 0.0]));
    assert!(near3(values[9], [0.9, 1.0, 0.0]));
    assert!(near(clip.channels[0].times[9], 0.3));
}

#[test]
fn centimetre_z_up_becomes_metre_y_up() {
    let verts = vec![0.0, 0.0, 100.0, 10.0, 0.0, 100.0, 0.0, 10.0, 100.0];
    let mut normals = Vec::new();
    for _ in 0..3 {
        normals.extend_from_slice(&[0.0, 0.0, 1.0]);
    }
    let geo = obj(
        "Geometry",
        1,
        "MarkerGeo",
        "Mesh",
        vec![
            array_node("Vertices", Prop::F64s(verts, false)),
            array_node("PolygonVertexIndex", Prop::I32s(vec![0, 1, !2], false)),
            n(
                "LayerElementNormal",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("Normals", Prop::F64s(normals, false)),
                ],
            ),
        ],
    );
    let mesh = obj("Model", 2, "Mesh", "Mesh", vec![]);
    let marker = obj(
        "Model",
        3,
        "Marker",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("Lcl Translation", "Lcl Translation", [0.0, 50.0, 0.0])],
        )],
    );
    let bytes = write_fbx(
        7400,
        &[
            settings(1.0, 2, 1),
            n("Objects", vec![], vec![geo, mesh, marker]),
            n("Connections", vec![], vec![oo(1, 2)]),
        ],
    );
    let scene = parse(&bytes).unwrap();
    assert!(scene.notes.iter().any(|n| n == "fbx_up_z_to_y"));
    assert!(scene.notes.iter().any(|n| n == "fbx_unit_cm_to_m"));
    let geo = &scene.geometries[0];
    assert!(
        near3(geo.positions[0], [0.0, 1.0, 0.0]),
        "{:?}",
        geo.positions[0]
    );
    assert!(
        near3(geo.positions[1], [0.1, 1.0, 0.0]),
        "{:?}",
        geo.positions[1]
    );
    assert!(
        near3(geo.positions[2], [0.0, 1.0, -0.1]),
        "{:?}",
        geo.positions[2]
    );
    assert!(near3(geo.normals[0], [0.0, 1.0, 0.0]));
    let marker = scene.nodes.iter().find(|n| n.name == "Marker").unwrap();
    assert!(
        near3(marker.translation, [0.0, 0.0, -0.5]),
        "{:?}",
        marker.translation
    );
}

fn triangle(id: i64, name: &str, verts: Vec<f64>, normal: [f64; 3], tangent: [f64; 3]) -> Node {
    let normals = normal.repeat(3);
    let tangents = tangent.repeat(3);
    obj(
        "Geometry",
        id,
        name,
        "Mesh",
        vec![
            array_node("Vertices", Prop::F64s(verts, false)),
            array_node("PolygonVertexIndex", Prop::I32s(vec![0, 1, !2], false)),
            n(
                "LayerElementNormal",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("Normals", Prop::F64s(normals, false)),
                ],
            ),
            n(
                "LayerElementTangent",
                vec![],
                vec![
                    string_node("MappingInformationType", "ByPolygonVertex"),
                    string_node("ReferenceInformationType", "Direct"),
                    array_node("Tangents", Prop::F64s(tangents, false)),
                ],
            ),
        ],
    )
}

#[test]
fn parented_translated_rotated_cube_is_baked_into_scene_space() {
    let geo = triangle(
        1,
        "BoxGeo",
        vec![0.0, 0.0, 0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 100.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    );
    let arm = obj(
        "Model",
        10,
        "Arm",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![
                p3("Lcl Translation", "Lcl Translation", [100.0, 0.0, 0.0]),
                p3("Lcl Rotation", "Lcl Rotation", [0.0, 90.0, 0.0]),
            ],
        )],
    );
    let box_model = obj(
        "Model",
        11,
        "Box",
        "Mesh",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("Lcl Translation", "Lcl Translation", [0.0, 100.0, 0.0])],
        )],
    );
    let scene = parse(&write_fbx(
        7400,
        &[
            settings(1.0, 1, 1),
            n("Objects", vec![], vec![geo, arm, box_model]),
            n("Connections", vec![], vec![oo(1, 11), oo(11, 10)]),
        ],
    ))
    .unwrap();
    let geo = &scene.geometries[0];
    assert!(
        near3(geo.positions[0], [1.0, 1.0, 0.0]),
        "{:?}",
        geo.positions[0]
    );
    assert!(
        near3(geo.positions[1], [1.0, 1.0, -1.0]),
        "{:?}",
        geo.positions[1]
    );
    assert!(
        near3(geo.positions[2], [2.0, 1.0, 0.0]),
        "{:?}",
        geo.positions[2]
    );
    assert!(
        near3(geo.normals[0], [0.0, 0.0, -1.0]),
        "{:?}",
        geo.normals[0]
    );
    assert!(
        near(geo.tangents[0][0], 1.0)
            && near(geo.tangents[0][1], 0.0)
            && near(geo.tangents[0][2], 0.0)
    );
}

#[test]
fn inherit_rrs_ignores_parent_scale_and_rrss_keeps_it() {
    let geo = |id, name| {
        triangle(
            id,
            name,
            vec![1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
        )
    };
    let parent = obj(
        "Model",
        10,
        "Parent",
        "Null",
        vec![n(
            "Properties70",
            vec![],
            vec![p3("Lcl Scaling", "Lcl Scaling", [2.0, 1.0, 1.0])],
        )],
    );
    let rrss = obj("Model", 11, "RrSs", "Mesh", vec![]);
    let rrs = obj(
        "Model",
        12,
        "Rrs",
        "Mesh",
        vec![n("Properties70", vec![], vec![pi("InheritType", 2)])],
    );
    let scene = parse(&write_fbx(
        7400,
        &[
            settings(100.0, 1, 1),
            n(
                "Objects",
                vec![],
                vec![geo(1, "A"), geo(2, "B"), parent, rrss, rrs],
            ),
            n(
                "Connections",
                vec![],
                vec![oo(1, 11), oo(2, 12), oo(11, 10), oo(12, 10)],
            ),
        ],
    ))
    .unwrap();
    let a = scene.geometries.iter().find(|g| g.name == "A").unwrap();
    let b = scene.geometries.iter().find(|g| g.name == "B").unwrap();
    assert!(
        near3(a.positions[0], [2.0, 0.0, 0.0]),
        "RrSs {:?}",
        a.positions[0]
    );
    assert!(
        near3(b.positions[0], [1.0, 0.0, 0.0]),
        "Rrs {:?}",
        b.positions[0]
    );
}

#[test]
fn all_six_rotation_orders_match_euler() {
    let orders = [
        EulerRot::XYZ,
        EulerRot::XZY,
        EulerRot::YZX,
        EulerRot::YXZ,
        EulerRot::ZXY,
        EulerRot::ZYX,
    ];
    let mut models = Vec::new();
    for (i, _) in orders.iter().enumerate() {
        models.push(obj(
            "Model",
            i as i64 + 1,
            &format!("R{i}"),
            "Null",
            vec![n(
                "Properties70",
                vec![],
                vec![
                    pi("RotationOrder", i as i32),
                    p3("Lcl Rotation", "Lcl Rotation", [20.0, 40.0, 60.0]),
                ],
            )],
        ));
    }
    let scene = parse(&write_fbx(
        7400,
        &[settings(100.0, 1, 1), n("Objects", vec![], models)],
    ))
    .unwrap();
    for (i, order) in orders.iter().enumerate() {
        let node = scene
            .nodes
            .iter()
            .find(|n| n.name == format!("R{i}"))
            .unwrap();
        assert_eq!(node.rotation_order, i as i32);
        assert!(
            quat_near(node.rotation, quat_euler(*order, [20.0, 40.0, 60.0])),
            "order {i} got {:?}",
            node.rotation
        );
    }
}

#[test]
fn truncated_and_corrupt_files_error_without_panic() {
    let cube = cube(7400, true);
    let mut samples: Vec<Vec<u8>> = vec![
        vec![],
        b"Kaydara FBX Binary".to_vec(),
        header(7400),
        header(6100),
        header(7800),
    ];
    let mut huge = header(7400);
    huge.extend_from_slice(&u32::MAX.to_le_bytes());
    huge.extend_from_slice(&1u32.to_le_bytes());
    huge.extend_from_slice(&4u32.to_le_bytes());
    huge.push(1);
    huge.extend_from_slice(b"A");
    samples.push(huge);
    let mut bad_count = header(7400);
    // node claims one int-array property with count u32::MAX
    let end = 27 + 13 + 1 + 13;
    bad_count.extend_from_slice(&(end as u32).to_le_bytes());
    bad_count.extend_from_slice(&1u32.to_le_bytes());
    bad_count.extend_from_slice(&13u32.to_le_bytes());
    bad_count.push(1);
    bad_count.push(b'A');
    bad_count.push(b'i');
    bad_count.extend_from_slice(&u32::MAX.to_le_bytes());
    bad_count.extend_from_slice(&0u32.to_le_bytes());
    bad_count.extend_from_slice(&0u32.to_le_bytes());
    samples.push(bad_count);
    samples.push(cube[..cube.len() / 2].to_vec());
    samples.push(nested(80));
    samples.push(bad_zlib());
    for sample in &samples {
        let result = std::panic::catch_unwind(|| parse(sample));
        assert!(result.is_ok(), "parser panicked");
        assert!(result.unwrap().is_err());
    }
    let mut garbage = cube.clone();
    for i in (27..garbage.len()).step_by(17) {
        garbage[i] ^= 0xff;
        let result = std::panic::catch_unwind(|| parse(&garbage));
        assert!(result.is_ok(), "parser panicked at {i}");
        garbage[i] ^= 0xff;
    }
    assert!(parse(&header(6100)).unwrap_err().is_unsupported());
    assert!(matches!(
        parse(&header(7400)).unwrap_err(),
        FbxError::Truncated { .. }
    ));
    assert!(matches!(parse(&[]).unwrap_err(), FbxError::BadMagic));
    let nested_err = parse(&nested(80)).unwrap_err();
    assert!(!nested_err.is_unsupported());
    assert!(parse(&bad_zlib())
        .unwrap_err()
        .to_string()
        .starts_with("AE-IMP-0613"));
}

fn header(version: u32) -> Vec<u8> {
    let mut buf = b"Kaydara FBX Binary  \x00\x1a\x00".to_vec();
    buf.extend_from_slice(&version.to_le_bytes());
    buf
}

fn nested(depth: usize) -> Vec<u8> {
    let mut node = n("N", vec![], vec![]);
    for _ in 1..depth {
        node = n("N", vec![], vec![node]);
    }
    write_fbx(7400, &[node])
}

fn bad_zlib() -> Vec<u8> {
    // One array property, encoding 1, four garbage bytes.
    let mut buf = header(7400);
    let payload = 1 + 4 + 4 + 4 + 4; // type, count, enc, len, garbage
    let end = 27 + 13 + 1 + payload;
    buf.extend_from_slice(&(end as u32).to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&(payload as u32).to_le_bytes());
    buf.push(1);
    buf.push(b'A');
    buf.push(b'd');
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&4u32.to_le_bytes());
    buf.extend_from_slice(&[0x00, 0x01, 0x02, 0x03]);
    buf.extend(std::iter::repeat_n(0, 13));
    buf
}
