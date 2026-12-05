//! Deterministic integration and round-trip tests for `aether-usd` (USDA & USDC).

use std::fs;
use std::path::PathBuf;

use aether_usd::{is_usdc_bytes, load_file, parse_bytes, UpAxis, UsdError};
use glam::Vec3;

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("aether_usd_test_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn approx_vec3(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    approx(a[0], b[0], eps) && approx(a[1], b[1], eps) && approx(a[2], b[2], eps)
}

// ---------------------------------------------------------------------------
// 1. Cube with xformOps + hierarchy (translate, rotateY, rotateXYZ, scale, orient, transform)
// ---------------------------------------------------------------------------

#[test]
fn usda_cube_with_xforms_and_hierarchy() {
    // 1x1x1 cube centered at origin, child translated by (2, 0, 0) and scaled by (2, 2, 2),
    // under parent rotated 90 deg about Y and translated by (0, 5, 0).
    // Local corner (0.5, 0.5, 0.5):
    //   child scale (2,2,2) -> (1, 1, 1)
    //   child translate (2,0,0) -> (3, 1, 1)
    //   parent rotateY(+90 deg): (x, y, z) -> (z, y, -x) => (1, 1, -3)
    //   parent translate (0,5,0) -> (1, 6, -3)
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
    defaultPrim = "Root"
)

def Xform "Root" {
    double3 xformOp:translate = (0, 5, 0)
    float xformOp:rotateY = 90
    uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:rotateY"]

    def Mesh "Cube" {
        double3 xformOp:translate = (2, 0, 0)
        float3 xformOp:scale = (2, 2, 2)
        uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:scale"]

        point3f[] points = [
            (-0.5, -0.5,  0.5), ( 0.5, -0.5,  0.5), ( 0.5,  0.5,  0.5), (-0.5,  0.5,  0.5),
            (-0.5, -0.5, -0.5), ( 0.5, -0.5, -0.5), ( 0.5,  0.5, -0.5), (-0.5,  0.5, -0.5)
        ]
        int[] faceVertexCounts = [4, 4, 4, 4, 4, 4]
        int[] faceVertexIndices = [
            0, 1, 2, 3,
            5, 4, 7, 6,
            4, 0, 3, 7,
            1, 5, 6, 2,
            3, 2, 6, 7,
            4, 5, 1, 0
        ]
    }
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    assert_eq!(scene.up_axis, UpAxis::Y);
    assert!((scene.meters_per_unit - 1.0).abs() < 1e-6);
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene.nodes[1].parent, Some(0));
    assert_eq!(scene.meshes.len(), 1);

    let cube = &scene.meshes[0];
    assert_eq!(cube.positions.len(), 8);
    assert_eq!(cube.indices.len(), 36); // 6 quads -> 12 triangles -> 36 indices

    // Verify bounds match rotated/translated box:
    // Child local box: x in [1, 3], y in [-1, 1], z in [-1, 1]
    // Parent rotateY(+90) + translate(0, 5, 0): x in [-1, 1], y in [4, 6], z in [-3, -1]
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &cube.positions {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    assert!(approx_vec3(min, [-1.0, 4.0, -3.0], 1e-4), "min={min:?}");
    assert!(approx_vec3(max, [1.0, 6.0, -1.0], 1e-4), "max={max:?}");
}

#[test]
fn usda_xform_orient_transform_invert_and_reset_stack() {
    // Test:
    // 1. `xformOp:transform` (USD row-vector translation in row 3)
    // 2. `xformOp:orient` (USD (w, x, y, z): +90 deg around Z => w=cos(45), k=sin(45))
    // 3. `!invert!xformOp:translate:pivot`
    // 4. `!resetXformStack!` ignoring parent translation (100, 0, 0)
    let c45 = std::f64::consts::FRAC_1_SQRT_2;
    let usda = format!(
        r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Xform "Parent" {{
    matrix4d xformOp:transform = ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (100, 0, 0, 1) )
    uniform token[] xformOpOrder = ["xformOp:transform"]

    def Mesh "ResetTri" {{
        double3 xformOp:translate:pivot = (1, 0, 0)
        quatf xformOp:orient = ({c45}, 0, 0, {c45})
        uniform token[] xformOpOrder = ["!resetXformStack!", "xformOp:translate:pivot", "xformOp:orient", "!invert!xformOp:translate:pivot"]

        point3f[] points = [(2, 0, 0), (3, 0, 0), (2, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
    }}
}}
"#
    );
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    let tri = &scene.meshes[0];
    // Point (2,0,0) rotated +90 deg around pivot (1,0,0) in XY:
    //   subtract pivot -> (1, 0, 0)
    //   rot +90 Z -> (0, 1, 0)
    //   add pivot -> (1, 1, 0)
    // Parent's (100, 0, 0) is reset by `!resetXformStack!`.
    assert!(
        approx_vec3(tri.positions[0], [1.0, 1.0, 0.0], 1e-4),
        "got {:?}",
        tri.positions[0]
    );
}

// ---------------------------------------------------------------------------
// 2. N-gon mesh (convex pentagon + concave L-polygon) & leftHanded orientation
// ---------------------------------------------------------------------------

#[test]
fn usda_ngon_triangulation_convex_and_concave() {
    // Face 0: concave L-shaped 6-gon in XY plane (area = 4 - 1 = 3.0)
    // Face 1: convex pentagon in XY plane (5 vertices -> 3 triangles)
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Mesh "Ngons" {
    point3f[] points = [
        (0, 0, 0), (2, 0, 0), (2, 1, 0), (1, 1, 0), (1, 2, 0), (0, 2, 0),
        (4, 0, 0), (6, 0, 0), (6.5, 1, 0), (5, 2, 0), (3.5, 1, 0)
    ]
    int[] faceVertexCounts = [6, 5]
    int[] faceVertexIndices = [
        0, 1, 2, 3, 4, 5,
        6, 7, 8, 9, 10
    ]
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    let mesh = &scene.meshes[0];
    // 6-gon -> 4 triangles, 5-gon -> 3 triangles => 7 triangles = 21 indices.
    assert_eq!(mesh.indices.len(), 21);

    // Verify the first 4 triangles (concave L-polygon) have total signed +Z area == 3.0
    // (a naive fan from vertex 0 would produce negative-area / overlapping triangles!).
    let mut area_z = 0.0f32;
    for tri in mesh.indices[..12].as_chunks::<3>().0 {
        let p0 = Vec3::from_array(mesh.positions[tri[0] as usize]);
        let p1 = Vec3::from_array(mesh.positions[tri[1] as usize]);
        let p2 = Vec3::from_array(mesh.positions[tri[2] as usize]);
        let cross = (p1 - p0).cross(p2 - p0);
        assert!(
            cross.z > 0.0,
            "concave ear triangle had inverted winding: cross={cross:?}"
        );
        area_z += 0.5 * cross.z;
    }
    assert!(
        approx(area_z, 3.0, 1e-4),
        "L-gon area={area_z}, expected 3.0"
    );
}

#[test]
fn usda_left_handed_orientation_reverses_winding() {
    // Clockwise triangle in XY when viewed from +Z; marked leftHanded so front face is +Z.
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Mesh "LeftHandedTri" {
    uniform token orientation = "leftHanded"
    point3f[] points = [(0, 0, 0), (0, 1, 0), (1, 0, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    let mesh = &scene.meshes[0];
    assert_eq!(mesh.indices.len(), 3);
    let p0 = Vec3::from_array(mesh.positions[mesh.indices[0] as usize]);
    let p1 = Vec3::from_array(mesh.positions[mesh.indices[1] as usize]);
    let p2 = Vec3::from_array(mesh.positions[mesh.indices[2] as usize]);
    let n = (p1 - p0).cross(p2 - p0).normalize();
    assert!(approx_vec3(n.to_array(), [0.0, 0.0, 1.0], 1e-4), "n={n:?}");
    for vnorm in &mesh.normals {
        assert!(approx_vec3(*vnorm, [0.0, 0.0, 1.0], 1e-4), "vn={vnorm:?}");
    }
}

// ---------------------------------------------------------------------------
// 3. faceVarying UVs with indices + uniform/vertex normals + displayColor
// ---------------------------------------------------------------------------

#[test]
fn usda_face_varying_indexed_uvs_and_display_color() {
    // Two quads sharing an edge (vertices 1 and 2) but with distinct UV seam values via
    // `primvars:st:indices` (faceVarying). Shared edge vertices must split so both seam UVs survive!
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Mesh "SeamQuads" {
    point3f[] points = [
        (0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0),
        (2, 0, 0), (2, 1, 0)
    ]
    int[] faceVertexCounts = [4, 4]
    int[] faceVertexIndices = [
        0, 1, 2, 3,
        1, 4, 5, 2
    ]
    normal3f[] normals = [(0, 0, 1), (0, 0, 1)] (
        interpolation = "uniform"
    )
    texCoord2f[] primvars:st = [(0, 0), (0.5, 0), (0.5, 1), (0, 1), (0.75, 0), (1, 0), (1, 1), (0.75, 1)] (
        interpolation = "faceVarying"
    )
    int[] primvars:st:indices = [0, 1, 2, 3, 4, 5, 6, 7]
    color3f[] primvars:displayColor = [(0.2, 0.4, 0.8)] (
        interpolation = "constant"
    )
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    let mesh = &scene.meshes[0];
    // 2 quads -> 4 triangles -> 12 indices.
    assert_eq!(mesh.indices.len(), 12);
    // Because vertices 1 and 2 have different UVs on face 0 (0.5) vs face 1 (0.75),
    // deduplication emits 8 distinct vertices instead of 6.
    assert_eq!(mesh.positions.len(), 8);
    assert_eq!(mesh.uvs.len(), 8);
    assert!(mesh.uvs.iter().any(|uv| approx(uv[0], 0.5, 1e-5)));
    assert!(mesh.uvs.iter().any(|uv| approx(uv[0], 0.75, 1e-5)));
    assert!(approx_vec3(
        mesh.display_color.unwrap(),
        [0.2, 0.4, 0.8],
        1e-5
    ));
}

// ---------------------------------------------------------------------------
// 4. GeomSubset material splits + UsdPreviewSurface + UsdUVTexture
// ---------------------------------------------------------------------------

#[test]
fn usda_geom_subset_materials_and_preview_surface() {
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Scope "Looks" {
    def Material "MetalMat" {
        token outputs:surface.connect = </Looks/MetalMat/PBR.outputs:surface>
        def Shader "PBR" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor.connect = </Looks/MetalMat/DiffTex.outputs:rgb>
            float inputs:metallic = 0.9
            float inputs:roughness = 0.2
            color3f inputs:emissiveColor = (0.1, 0.2, 0.3)
            float inputs:opacity = 0.85
            float inputs:opacityThreshold = 0.5
            normal3f inputs:normal.connect = </Looks/MetalMat/NormTex.outputs:rgb>
        }
        def Shader "DiffTex" {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @textures/metal_albedo.png@
            float3 outputs:rgb
        }
        def Shader "NormTex" {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @textures/metal_normal.png@
            float3 outputs:rgb
        }
    }

    def Material "PlasticMat" {
        token outputs:surface.connect = </Looks/PlasticMat/PBR.outputs:surface>
        def Shader "PBR" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (0.8, 0.1, 0.1)
            float inputs:metallic = 0.0
            float inputs:roughness = 0.7
        }
    }
}

def Mesh "TwoFaceBoard" {
    uniform bool doubleSided = 1
    rel material:binding = </Looks/PlasticMat>
    point3f[] points = [
        (0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0),
        (2, 0, 0), (2, 1, 0)
    ]
    int[] faceVertexCounts = [4, 4]
    int[] faceVertexIndices = [
        0, 1, 2, 3,
        1, 4, 5, 2
    ]

    def GeomSubset "MetalFace" {
        uniform token elementType = "face"
        int[] indices = [1]
        rel material:binding = </Looks/MetalMat>
    }
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    assert_eq!(scene.materials.len(), 2);
    assert_eq!(scene.meshes.len(), 2);

    let metal_part = scene
        .meshes
        .iter()
        .find(|m| m.subset_name.as_deref() == Some("MetalFace"))
        .unwrap();
    let default_part = scene
        .meshes
        .iter()
        .find(|m| m.subset_name.is_none())
        .unwrap();
    assert!(metal_part.double_sided);
    assert_eq!(metal_part.indices.len(), 6); // 1 quad = 2 tris
    assert_eq!(default_part.indices.len(), 6);

    let metal_mat = &scene.materials[metal_part.material_index.unwrap()];
    assert_eq!(metal_mat.name, "MetalMat");
    assert!(approx(metal_mat.metallic, 0.9, 1e-5));
    assert!(approx(metal_mat.roughness, 0.2, 1e-5));
    assert!(approx(metal_mat.opacity, 0.85, 1e-5));
    assert!(approx(metal_mat.opacity_threshold, 0.5, 1e-5));
    assert!(approx_vec3(metal_mat.emissive_color, [0.1, 0.2, 0.3], 1e-5));
    assert_eq!(
        metal_mat.diffuse_texture.as_ref().unwrap().asset_path,
        "textures/metal_albedo.png"
    );
    assert_eq!(
        metal_mat.normal_texture.as_ref().unwrap().asset_path,
        "textures/metal_normal.png"
    );

    let plastic_mat = &scene.materials[default_part.material_index.unwrap()];
    assert_eq!(plastic_mat.name, "PlasticMat");
    assert!(approx_vec3(
        plastic_mat.diffuse_color,
        [0.8, 0.1, 0.1],
        1e-5
    ));
    assert!(approx(plastic_mat.roughness, 0.7, 1e-5));
}

// ---------------------------------------------------------------------------
// 5. Z-up with metersPerUnit = 0.01 (centimetres -> Y-up metres)
// ---------------------------------------------------------------------------

#[test]
fn usda_z_up_cm_converts_to_y_up_metres() {
    // Point at (100, 200, 300) cm in Z-up:
    //   cm -> m: (1, 2, 3)
    //   Z-up -> Y-up `(x, y, z) -> (x, z, -y)`: (1, 3, -2)
    let usda = r#"#usda 1.0
(
    upAxis = "Z"
    metersPerUnit = 0.01
)

def Mesh "ZUpTri" {
    point3f[] points = [(100, 200, 300), (200, 200, 300), (100, 200, 400)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    assert_eq!(scene.up_axis, UpAxis::Z);
    assert!((scene.meters_per_unit - 0.01).abs() < 1e-9);
    assert!(scene.notes.iter().any(|n| n == "usd_up_z_to_y"));
    assert!(scene.notes.iter().any(|n| n == "usd_unit_cm_to_m"));

    let mesh = &scene.meshes[0];
    assert!(
        approx_vec3(mesh.positions[0], [1.0, 3.0, -2.0], 1e-4),
        "p0={:?}",
        mesh.positions[0]
    );
    assert!(
        approx_vec3(mesh.positions[1], [2.0, 3.0, -2.0], 1e-4),
        "p1={:?}",
        mesh.positions[1]
    );
    assert!(
        approx_vec3(mesh.positions[2], [1.0, 4.0, -2.0], 1e-4),
        "p2={:?}",
        mesh.positions[2]
    );
}

// ---------------------------------------------------------------------------
// 6. Composition: external reference, subLayer, strongest-opinion override, path remap
// ---------------------------------------------------------------------------

#[test]
fn usda_composition_references_sublayers_and_strongest_opinion() {
    let dir = ScratchDir::new("compose");

    let prop_usda = r#"#usda 1.0
(
    defaultPrim = "Prop"
)

def Xform "Prop" {
    def Material "Mat" {
        token outputs:surface.connect = </Prop/Mat/Shader.outputs:surface>
        def Shader "Shader" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (0.1, 0.2, 0.9)
            float inputs:roughness = 0.8
        }
    }

    def Mesh "Body" {
        rel material:binding = </Prop/Mat>
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
    }
}
"#;
    fs::write(dir.0.join("prop.usda"), prop_usda).unwrap();

    let sub_usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)

def Xform "StageRoot" {
    double3 xformOp:translate = (0, 99, 0)
    uniform token[] xformOpOrder = ["xformOp:translate"]

    def Xform "Disabled" {
        def Mesh "HiddenTri" {
            point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
            int[] faceVertexCounts = [3]
            int[] faceVertexIndices = [0, 1, 2]
        }
    }
}
"#;
    fs::write(dir.0.join("base.usda"), sub_usda).unwrap();

    // Root layer:
    // - subLayers `base.usda`, overrides `/StageRoot`'s translate from (0, 99, 0) -> (5, 0, 0),
    //   and deactivates `/StageRoot/Disabled` (`active = false`)
    // - references `@prop.usda@` at `/StageRoot/MyProp`, overriding `/StageRoot/MyProp/Mat/Shader`'s
    //   roughness from 0.8 -> 0.15!
    let root_usda = r#"#usda 1.0
(
    subLayers = [
        @base.usda@
    ]
)

over "StageRoot" {
    double3 xformOp:translate = (5, 0, 0)

    over "Disabled" (
        active = false
    ) {
    }

    def Xform "MyProp" (
        prepend references = @prop.usda@
    ) {
        over "Mat" {
            over "Shader" {
                float inputs:roughness = 0.15
            }
        }
    }
}
"#;
    let root_path = dir.0.join("root.usda");
    fs::write(&root_path, root_usda).unwrap();

    let scene = load_file(&root_path).unwrap();
    // Disabled mesh skipped; only the referenced `Body` remains.
    assert_eq!(scene.meshes.len(), 1);
    let body = &scene.meshes[0];
    // Root's translate (5, 0, 0) beat subLayer's (0, 99, 0).
    assert!(
        approx_vec3(body.positions[0], [5.0, 0.0, 0.0], 1e-4),
        "p0={:?}",
        body.positions[0]
    );
    // Internal material binding `</Prop/Mat>` was remapped to `</StageRoot/MyProp/Mat>`
    // AND root's override set roughness = 0.15 while preserving referenced diffuseColor!
    let mat = &scene.materials[body.material_index.expect("remapped material binding")];
    assert_eq!(mat.path, "/StageRoot/MyProp/Mat");
    assert!(approx_vec3(mat.diffuse_color, [0.1, 0.2, 0.9], 1e-5));
    assert!(approx(mat.roughness, 0.15, 1e-5));
}

// ---------------------------------------------------------------------------
// 7. SkelRoot / Skeleton / SkelAnimation + timeSamples
// ---------------------------------------------------------------------------

#[test]
fn usda_skeleton_and_skel_animation_timesamples() {
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
    timeCodesPerSecond = 24
    startTimeCode = 0
)

def SkelRoot "Char" {
    def Skeleton "Rig" {
        uniform token[] joints = ["Root", "Root/Arm"]
        uniform matrix4d[] bindTransforms = [
            ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1) ),
            ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 2, 0, 1) )
        ]
        uniform matrix4d[] restTransforms = [
            ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1) ),
            ( (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 2, 0, 1) )
        ]
        rel skel:animationSource = </Char/Walk>
    }

    def SkelAnimation "Walk" {
        uniform token[] joints = ["Root", "Root/Arm"]
        float3[] translations.timeSamples = {
            0: [(0, 0, 0), (0, 2, 0)],
            24: [(0, 1, 0), (0, 2, 0)]
        }
        quatf[] rotations.timeSamples = {
            0: [(1, 0, 0, 0), (1, 0, 0, 0)],
            24: [(1, 0, 0, 0), (0.70710678, 0, 0, 0.70710678)]
        }
    }

    def Mesh "SkinTri" {
        rel skel:skeleton = </Char/Rig>
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 2, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        int[] primvars:skel:jointIndices = [0, 1, 0, 1, 1, 0] (
            interpolation = "vertex"
            elementSize = 2
        )
        float[] primvars:skel:jointWeights = [1.0, 0.0, 0.5, 0.5, 0.75, 0.25] (
            interpolation = "vertex"
            elementSize = 2
        )
    }
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    assert_eq!(scene.joints.len(), 2);
    assert_eq!(scene.joints[0].parent, None);
    assert_eq!(scene.joints[1].parent, Some(0));
    assert!(approx_vec3(
        scene.joints[1].translation,
        [0.0, 2.0, 0.0],
        1e-4
    ));
    // Inverse bind of translate (0, 2, 0) has col 3 = (0, -2, 0, 1).
    assert!(approx(scene.joints[1].inverse_bind[3][1], -2.0, 1e-4));

    assert_eq!(scene.clips.len(), 1);
    assert_eq!(scene.clips[0].name, "Walk");
    assert!(approx(scene.clips[0].duration, 1.0, 1e-4));

    let skin = &scene.meshes[0];
    assert_eq!(skin.skin_joints.len(), 3);
    assert_eq!(skin.skin_weights.len(), 3);
    assert_eq!(skin.skin_joints[1], [0, 1, 0, 0]);
    assert!(approx(skin.skin_weights[1][0], 0.5, 1e-4));
    assert!(approx(skin.skin_weights[1][1], 0.5, 1e-4));
}

// ---------------------------------------------------------------------------
// 8. Hand-built binary USDC crate v0.8.0 fixture (LZ4 + Usd_IntegerCompression)
// ---------------------------------------------------------------------------

struct CrateBuilder {
    buf: Vec<u8>,
    tokens: Vec<String>,
    strings: Vec<u32>,
    fields: Vec<(u32, u64)>,
    fieldsets: Vec<u32>,
    paths: Vec<(u32, i32, i32)>,
    specs: Vec<(u32, u32, u32)>,
}

impl CrateBuilder {
    fn new() -> Self {
        let mut buf = vec![0u8; 88];
        buf[0..8].copy_from_slice(b"PXR-USDC");
        buf[8] = 0;
        buf[9] = 8;
        buf[10] = 0;
        Self {
            buf,
            tokens: Vec::new(),
            strings: Vec::new(),
            fields: Vec::new(),
            fieldsets: Vec::new(),
            paths: Vec::new(),
            specs: Vec::new(),
        }
    }

    fn tok(&mut self, s: &str) -> u32 {
        if let Some(pos) = self.tokens.iter().position(|t| t == s) {
            return pos as u32;
        }
        let id = self.tokens.len() as u32;
        self.tokens.push(s.to_string());
        id
    }

    fn add_field(&mut self, key: &str, rep: u64) -> u32 {
        let tk = self.tok(key);
        let id = self.fields.len() as u32;
        self.fields.push((tk, rep));
        id
    }

    fn add_fieldset(&mut self, field_ids: &[u32]) -> u32 {
        let start = self.fieldsets.len() as u32;
        self.fieldsets.extend_from_slice(field_ids);
        self.fieldsets.push(u32::MAX);
        start
    }

    fn add_single_fieldset(&mut self, key: &str, rep: u64) -> u32 {
        let fid = self.add_field(key, rep);
        self.add_fieldset(&[fid])
    }

    fn rep_inlined(type_id: u8, payload: u64) -> u64 {
        (1u64 << 62) | ((type_id as u64) << 48) | (payload & ((1u64 << 48) - 1))
    }

    fn rep_external(type_id: u8, offset: u64, is_array: bool, is_compressed: bool) -> u64 {
        let mut r = ((type_id as u64) << 48) | (offset & ((1u64 << 48) - 1));
        if is_array {
            r |= 1u64 << 63;
        }
        if is_compressed {
            r |= 1u64 << 61;
        }
        r
    }

    fn write_vec3f(&mut self, v: [f32; 3]) -> u64 {
        let off = self.buf.len() as u64;
        for c in v {
            self.buf.extend_from_slice(&c.to_le_bytes());
        }
        Self::rep_external(24, off, false, false)
    }

    fn write_vec3f_array(&mut self, arr: &[[f32; 3]]) -> u64 {
        let off = self.buf.len() as u64;
        self.buf
            .extend_from_slice(&(arr.len() as u64).to_le_bytes());
        for v in arr {
            for c in v {
                self.buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        Self::rep_external(24, off, true, false)
    }

    fn write_vec2f_array(&mut self, arr: &[[f32; 2]]) -> u64 {
        let off = self.buf.len() as u64;
        self.buf
            .extend_from_slice(&(arr.len() as u64).to_le_bytes());
        for v in arr {
            for c in v {
                self.buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        Self::rep_external(20, off, true, false)
    }

    fn write_token_array(&mut self, toks: &[&str]) -> u64 {
        let ids: Vec<u32> = toks.iter().map(|t| self.tok(t)).collect();
        let off = self.buf.len() as u64;
        self.buf
            .extend_from_slice(&(ids.len() as u64).to_le_bytes());
        for id in ids {
            self.buf.extend_from_slice(&id.to_le_bytes());
        }
        Self::rep_external(11, off, true, false)
    }

    fn write_compressed_i32_array(&mut self, vals: &[i32]) -> u64 {
        let off = self.buf.len() as u64;
        self.buf
            .extend_from_slice(&(vals.len() as u64).to_le_bytes());
        let comp = encode_compressed_i32s(vals);
        self.buf
            .extend_from_slice(&(comp.len() as u64).to_le_bytes());
        self.buf.extend_from_slice(&comp);
        Self::rep_external(3, off, true, true)
    }

    fn write_compressed_float_lut_array(&mut self, lut: &[f32], indices: &[u32]) -> u64 {
        let off = self.buf.len() as u64;
        self.buf
            .extend_from_slice(&(indices.len() as u64).to_le_bytes());
        self.buf.push(b't');
        self.buf
            .extend_from_slice(&(lut.len() as u32).to_le_bytes());
        for v in lut {
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
        let signed: Vec<i32> = indices.iter().map(|&x| x as i32).collect();
        let comp = encode_compressed_i32s(&signed);
        self.buf
            .extend_from_slice(&(comp.len() as u64).to_le_bytes());
        self.buf.extend_from_slice(&comp);
        Self::rep_external(8, off, true, true)
    }

    fn finish(mut self) -> Vec<u8> {
        let mut toc: Vec<(&str, usize, usize)> = Vec::new();

        // TOKENS section (LZ4 compressed NUL-terminated strings).
        {
            let start = self.buf.len();
            let mut raw = Vec::new();
            for t in &self.tokens {
                raw.extend_from_slice(t.as_bytes());
                raw.push(0);
            }
            let comp = tf_lz4_compress(&raw);
            self.buf
                .extend_from_slice(&(self.tokens.len() as u64).to_le_bytes());
            self.buf
                .extend_from_slice(&(raw.len() as u64).to_le_bytes());
            self.buf
                .extend_from_slice(&(comp.len() as u64).to_le_bytes());
            self.buf.extend_from_slice(&comp);
            toc.push(("TOKENS", start, self.buf.len() - start));
        }

        // STRINGS section.
        {
            let start = self.buf.len();
            self.buf
                .extend_from_slice(&(self.strings.len() as u64).to_le_bytes());
            for &ti in &self.strings {
                self.buf.extend_from_slice(&ti.to_le_bytes());
            }
            toc.push(("STRINGS", start, self.buf.len() - start));
        }

        // FIELDS section.
        {
            let start = self.buf.len();
            let n = self.fields.len();
            self.buf.extend_from_slice(&(n as u64).to_le_bytes());
            let tok_ids: Vec<i32> = self.fields.iter().map(|&(t, _)| t as i32).collect();
            let comp_toks = encode_compressed_i32s(&tok_ids);
            self.buf
                .extend_from_slice(&(comp_toks.len() as u64).to_le_bytes());
            self.buf.extend_from_slice(&comp_toks);
            let mut reps_raw = Vec::with_capacity(n * 8);
            for &(_, r) in &self.fields {
                reps_raw.extend_from_slice(&r.to_le_bytes());
            }
            let comp_reps = tf_lz4_compress(&reps_raw);
            self.buf
                .extend_from_slice(&(comp_reps.len() as u64).to_le_bytes());
            self.buf.extend_from_slice(&comp_reps);
            toc.push(("FIELDS", start, self.buf.len() - start));
        }

        // FIELDSETS section.
        {
            let start = self.buf.len();
            self.buf
                .extend_from_slice(&(self.fieldsets.len() as u64).to_le_bytes());
            let signed: Vec<i32> = self.fieldsets.iter().map(|&v| v as i32).collect();
            let comp = encode_compressed_i32s(&signed);
            self.buf
                .extend_from_slice(&(comp.len() as u64).to_le_bytes());
            self.buf.extend_from_slice(&comp);
            toc.push(("FIELDSETS", start, self.buf.len() - start));
        }

        // PATHS section.
        {
            let start = self.buf.len();
            let n = self.paths.len();
            self.buf.extend_from_slice(&(n as u64).to_le_bytes());
            self.buf.extend_from_slice(&(n as u64).to_le_bytes());
            let pids: Vec<i32> = self.paths.iter().map(|&(p, _, _)| p as i32).collect();
            let etoks: Vec<i32> = self.paths.iter().map(|&(_, e, _)| e).collect();
            let jumps: Vec<i32> = self.paths.iter().map(|&(_, _, j)| j).collect();
            for arr in [&pids, &etoks, &jumps] {
                let comp = encode_compressed_i32s(arr);
                self.buf
                    .extend_from_slice(&(comp.len() as u64).to_le_bytes());
                self.buf.extend_from_slice(&comp);
            }
            toc.push(("PATHS", start, self.buf.len() - start));
        }

        // SPECS section.
        {
            let start = self.buf.len();
            let n = self.specs.len();
            self.buf.extend_from_slice(&(n as u64).to_le_bytes());
            let p_idx: Vec<i32> = self.specs.iter().map(|&(p, _, _)| p as i32).collect();
            let fs_idx: Vec<i32> = self.specs.iter().map(|&(_, f, _)| f as i32).collect();
            let st: Vec<i32> = self.specs.iter().map(|&(_, _, s)| s as i32).collect();
            for arr in [&p_idx, &fs_idx, &st] {
                let comp = encode_compressed_i32s(arr);
                self.buf
                    .extend_from_slice(&(comp.len() as u64).to_le_bytes());
                self.buf.extend_from_slice(&comp);
            }
            toc.push(("SPECS", start, self.buf.len() - start));
        }

        // TOC at end.
        let toc_offset = self.buf.len() as i64;
        self.buf[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        self.buf
            .extend_from_slice(&(toc.len() as u64).to_le_bytes());
        for (name, start, size) in toc {
            let mut nbuf = [0u8; 16];
            nbuf[..name.len()].copy_from_slice(name.as_bytes());
            self.buf.extend_from_slice(&nbuf);
            self.buf.extend_from_slice(&(start as i64).to_le_bytes());
            self.buf.extend_from_slice(&(size as i64).to_le_bytes());
        }
        self.buf
    }
}

fn tf_lz4_compress(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8]; // nChunks == 0 (single LZ4 block)
    out.extend_from_slice(&lz4_flex::block::compress(raw));
    out
}

fn encode_compressed_i32s(vals: &[i32]) -> Vec<u8> {
    let count = vals.len();
    let code_bytes = (count * 2).div_ceil(8);
    let mut encoded = Vec::new();
    // Pick commonValue = 1 so sequential deltas encode as 2-bit code 0!
    let common: i32 = 1;
    encoded.extend_from_slice(&common.to_le_bytes());
    let mut codes = vec![0u8; code_bytes];
    let mut vints = Vec::new();
    let mut prev: i32 = 0;
    for (i, &v) in vals.iter().enumerate() {
        let delta = v.wrapping_sub(prev);
        prev = v;
        let code: u8 = if delta == common {
            0
        } else if i8::try_from(delta).is_ok() {
            vints.push(delta as i8 as u8);
            1
        } else if i16::try_from(delta).is_ok() {
            vints.extend_from_slice(&(delta as i16).to_le_bytes());
            2
        } else {
            vints.extend_from_slice(&delta.to_le_bytes());
            3
        };
        codes[i / 4] |= code << ((i % 4) * 2);
    }
    encoded.extend_from_slice(&codes);
    encoded.extend_from_slice(&vints);
    tf_lz4_compress(&encoded)
}

#[test]
fn usdc_binary_crate_mesh_xform_and_compressed_arrays_roundtrip() {
    let mut b = CrateBuilder::new();
    let t_empty = b.tok("");
    assert_eq!(t_empty, 0);
    let t_root = b.tok("World");
    let t_mesh = b.tok("Quad");
    let t_pts = b.tok("points");
    let t_fvc = b.tok("faceVertexCounts");
    let t_fvi = b.tok("faceVertexIndices");
    let t_st = b.tok("primvars:st");
    let t_xlat = b.tok("xformOp:translate");
    let t_xord = b.tok("xformOpOrder");
    let t_opac = b.tok("primvars:displayOpacity");

    // Path tree (indices 0..10):
    // 0: "/"              (child -> 1, jump = 0)
    // 1: "/World"         (child -> 2, jump = 0)
    // 2: "/World.xformOp:translate" (sibling -> 3, jump = -2)
    // 3: "/World.xformOpOrder"      (sibling -> 4, jump = -2)
    // 4: "/World/Quad"              (child -> 5, jump = 0)
    // 5: "/World/Quad.points"       (sibling -> 6, jump = -2)
    // 6: "/World/Quad.faceVertexCounts" (sibling -> 7, jump = -2)
    // 7: "/World/Quad.faceVertexIndices" (sibling -> 8, jump = -2)
    // 8: "/World/Quad.primvars:st"  (sibling -> 9, jump = -2)
    // 9: "/World/Quad.primvars:displayOpacity" (leaf, jump = -1)
    b.paths = vec![
        (0, t_empty as i32, 0),
        (1, t_root as i32, 0),
        (2, -(t_xlat as i32), -2),
        (3, -(t_xord as i32), -2),
        (4, t_mesh as i32, 0),
        (5, -(t_pts as i32), -2),
        (6, -(t_fvc as i32), -2),
        (7, -(t_fvi as i32), -2),
        (8, -(t_st as i32), -2),
        (9, -(t_opac as i32), -1),
    ];

    // Pseudo-root: upAxis = "Z", metersPerUnit = 0.01 (inlined f32-representable double).
    let t_z = b.tok("Z");
    let f_up = b.add_field("upAxis", CrateBuilder::rep_inlined(11, t_z as u64));
    let f_mpu = b.add_field(
        "metersPerUnit",
        CrateBuilder::rep_inlined(9, 0.01f32.to_bits() as u64),
    );
    let fs_root = b.add_fieldset(&[f_up, f_mpu]);

    // /World Xform
    let t_xform = b.tok("Xform");
    let f_def = b.add_field("specifier", CrateBuilder::rep_inlined(42, 0));
    let f_txform = b.add_field("typeName", CrateBuilder::rep_inlined(11, t_xform as u64));
    let fs_world = b.add_fieldset(&[f_def, f_txform]);

    // /World.xformOp:translate = (0, 0, 200) cm
    let rep_t = b.write_vec3f([0.0, 0.0, 200.0]);
    let f_t_def = b.add_field("default", rep_t);
    let fs_xlat = b.add_fieldset(&[f_t_def]);

    // /World.xformOpOrder = ["xformOp:translate"]
    let rep_ord = b.write_token_array(&["xformOp:translate"]);
    let f_ord_def = b.add_field("default", rep_ord);
    let fs_xord = b.add_fieldset(&[f_ord_def]);

    // /World/Quad Mesh
    let t_mesh_ty = b.tok("Mesh");
    let f_tmesh = b.add_field("typeName", CrateBuilder::rep_inlined(11, t_mesh_ty as u64));
    let fs_quad = b.add_fieldset(&[f_def, f_tmesh]);

    // points
    let rep_pts = b.write_vec3f_array(&[
        [0.0, 0.0, 0.0],
        [100.0, 0.0, 0.0],
        [100.0, 100.0, 0.0],
        [0.0, 100.0, 0.0],
    ]);
    let f_pts = b.add_field("default", rep_pts);
    let fs_pts = b.add_fieldset(&[f_pts]);

    // faceVertexCounts (integer compressed!)
    let rep_fvc = b.write_compressed_i32_array(&[4]);
    let f_fvc = b.add_field("default", rep_fvc);
    let fs_fvc = b.add_fieldset(&[f_fvc]);

    // faceVertexIndices (integer compressed!)
    let rep_fvi = b.write_compressed_i32_array(&[0, 1, 2, 3]);
    let f_fvi = b.add_field("default", rep_fvi);
    let fs_fvi = b.add_fieldset(&[f_fvi]);

    // primvars:st (vertex interpolation)
    let rep_st = b.write_vec2f_array(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    let t_vert = b.tok("vertex");
    let f_st = b.add_field("default", rep_st);
    let f_st_interp = b.add_field(
        "interpolation",
        CrateBuilder::rep_inlined(11, t_vert as u64),
    );
    let fs_st = b.add_fieldset(&[f_st, f_st_interp]);

    // primvars:displayOpacity (compressed float LUT `'t'` array!)
    let rep_op = b.write_compressed_float_lut_array(&[0.75], &[0]);
    let f_op = b.add_field("default", rep_op);
    let fs_op = b.add_fieldset(&[f_op]);

    b.specs = vec![
        (0, fs_root, 7),  // PseudoRoot
        (1, fs_world, 6), // Prim /World
        (2, fs_xlat, 1),  // Attr translate
        (3, fs_xord, 1),  // Attr xformOpOrder
        (4, fs_quad, 6),  // Prim /World/Quad
        (5, fs_pts, 1),   // Attr points
        (6, fs_fvc, 1),   // Attr faceVertexCounts
        (7, fs_fvi, 1),   // Attr faceVertexIndices
        (8, fs_st, 1),    // Attr primvars:st
        (9, fs_op, 1),    // Attr primvars:displayOpacity
    ];

    let bytes = b.finish();
    assert!(is_usdc_bytes(&bytes));

    let scene = parse_bytes(&bytes, None).unwrap();
    assert_eq!(scene.up_axis, UpAxis::Z);
    assert!((scene.meters_per_unit - 0.01).abs() < 1e-6);
    assert_eq!(scene.meshes.len(), 1);

    let quad = &scene.meshes[0];
    assert_eq!(quad.name, "Quad");
    assert_eq!(quad.positions.len(), 4);
    assert_eq!(quad.indices.len(), 6);
    assert_eq!(quad.uvs.len(), 4);
    assert!(approx(quad.display_opacity.unwrap(), 0.75, 1e-5));

    // Z-up + cm->m + translate (0, 0, 200) cm -> every vertex sits at Y = 2.0 m,
    // X in [0, 1], Z in [-1, 0]!
    assert!(
        approx_vec3(quad.positions[0], [0.0, 2.0, 0.0], 1e-4),
        "positions={:?}",
        quad.positions
    );
    assert!(
        approx_vec3(quad.positions[1], [1.0, 2.0, 0.0], 1e-4),
        "positions={:?}",
        quad.positions
    );
    assert!(
        approx_vec3(quad.positions[2], [1.0, 2.0, -1.0], 1e-4),
        "positions={:?}",
        quad.positions
    );
    assert!(
        approx_vec3(quad.positions[3], [0.0, 2.0, -1.0], 1e-4),
        "positions={:?}",
        quad.positions
    );
}

#[test]
fn error_paths_are_clean_and_never_panic() {
    assert!(matches!(parse_bytes(b"", None), Err(UsdError::NotUsd(_))));
    assert!(matches!(
        parse_bytes(b"PK\x03\x04fakeusdz", None),
        Err(UsdError::Unsupported(_))
    ));
    assert!(matches!(
        parse_bytes(b"PXR-USDC\x00\x08\x00", None),
        Err(UsdError::NotUsd(_))
    ));
    let mut bad_toc = vec![0u8; 88];
    bad_toc[0..8].copy_from_slice(b"PXR-USDC");
    bad_toc[9] = 8;
    bad_toc[16..24].copy_from_slice(&99999i64.to_le_bytes());
    assert!(matches!(
        parse_bytes(&bad_toc, None),
        Err(UsdError::Corrupt(_))
    ));
}

#[test]
fn usda_euler_order_rotate_xyz_vs_zyx_and_timesamples_and_x_up() {
    // Point (0, 1, 0):
    // - rotateXYZ (90, 0, 90): X first -> (0, 0, 1), then Z (+90 about Z) -> (0, 0, 1)
    // - rotateZYX (90, 0, 90): Z first -> (-1, 0, 0), then X (+90 about X) -> (-1, 0, 0)
    let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
    startTimeCode = 10
)

def Mesh "EulerXYZ" {
    float3 xformOp:rotateXYZ = (90, 0, 90)
    double3 xformOp:translate.timeSamples = {
        0: (0, 0, 0),
        10: (1, 2, 3),
        20: (9, 9, 9)
    }
    uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:rotateXYZ"]
    point3f[] points = [(0, 1, 0), (1, 1, 0), (0, 2, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}

def Mesh "EulerZYX" {
    float3 xformOp:rotateZYX = (90, 0, 90)
    uniform token[] xformOpOrder = ["xformOp:rotateZYX"]
    point3f[] points = [(0, 1, 0), (1, 1, 0), (0, 2, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
"#;
    let scene = parse_bytes(usda.as_bytes(), None).unwrap();
    assert_eq!(scene.meshes.len(), 2);
    // EulerXYZ: (0,1,0) -> Rx(90)=(0,0,1) -> Rz(90)=(0,0,1) + translate@t=10 (1,2,3) = (1, 2, 4)
    assert!(
        approx_vec3(scene.meshes[0].positions[0], [1.0, 2.0, 4.0], 1e-4),
        "xyz={:?}",
        scene.meshes[0].positions[0]
    );
    // EulerZYX: (0,1,0) -> Rz(90)=(-1,0,0) -> Rx(90)=(-1,0,0)
    assert!(
        approx_vec3(scene.meshes[1].positions[0], [-1.0, 0.0, 0.0], 1e-4),
        "zyx={:?}",
        scene.meshes[1].positions[0]
    );

    // Omitted metersPerUnit defaults to 0.01 (OpenUSD spec) and upAxis = "X" maps (x,y,z)->(-y,x,z).
    let x_up = r#"#usda 1.0
(
    upAxis = "X"
)
def Mesh "XUp" {
    point3f[] points = [(100, 200, 300), (100, 300, 300), (200, 200, 300)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
"#;
    let x_scene = parse_bytes(x_up.as_bytes(), None).unwrap();
    assert_eq!(x_scene.up_axis, UpAxis::X);
    assert!((x_scene.meters_per_unit - 0.01).abs() < 1e-9);
    assert!(
        approx_vec3(x_scene.meshes[0].positions[0], [-2.0, 1.0, 3.0], 1e-4),
        "xup={:?}",
        x_scene.meshes[0].positions[0]
    );
}

#[test]
fn usda_payload_inherits_variants_and_cycle_guard() {
    let dir = ScratchDir::new("payload_variants");
    let payload_usda = r#"#usda 1.0
(
    defaultPrim = "BoxPayload"
)
def Mesh "BoxPayload" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
"#;
    fs::write(dir.0.join("box.usda"), payload_usda).unwrap();

    // Self-referencing cycle file must terminate cleanly without stack overflow.
    let cycle_usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)
class "_RedProto" {
    color3f[] primvars:displayColor = [(0.9, 0.1, 0.1)]
}
def "Item" (
    payload = @box.usda@
    inherits = </_RedProto>
    variants = {
        string size = "big"
    }
    prepend references = </Item>
) {
    variantSet "size" = {
        "small" {
            float3 xformOp:scale = (0.5, 0.5, 0.5)
            uniform token[] xformOpOrder = ["xformOp:scale"]
        }
        "big" {
            float3 xformOp:scale = (3, 3, 3)
            uniform token[] xformOpOrder = ["xformOp:scale"]
        }
    }
}
"#;
    let root_path = dir.0.join("main.usda");
    fs::write(&root_path, cycle_usda).unwrap();

    let scene = load_file(&root_path).unwrap();
    assert_eq!(scene.meshes.len(), 1);
    let m = &scene.meshes[0];
    // Variant "big" scaled (1, 0, 0) -> (3, 0, 0); class "_RedProto" supplied displayColor.
    assert!(approx_vec3(m.positions[1], [3.0, 0.0, 0.0], 1e-4));
    assert!(approx_vec3(m.display_color.unwrap(), [0.9, 0.1, 0.1], 1e-4));
    assert!(scene.notes.iter().any(|n| n.contains("cycle")));
}

#[test]
fn usdc_material_binding_listop_inlined_matrix_and_integral_float_array() {
    let mut b = CrateBuilder::new();
    let t_empty = b.tok("");
    let t_mesh = b.tok("Tri");
    let t_pts = b.tok("points");
    let t_fvc = b.tok("faceVertexCounts");
    let t_fvi = b.tok("faceVertexIndices");
    let t_xform = b.tok("xformOp:transform");
    let t_xord = b.tok("xformOpOrder");
    let t_bind = b.tok("material:binding");
    let t_mat = b.tok("Mat");
    let t_surf = b.tok("outputs:surface");
    let t_shd = b.tok("PBR");
    let t_id = b.tok("info:id");
    let t_diff = b.tok("inputs:diffuseColor");
    let t_rough = b.tok("inputs:roughness");
    let t_opac = b.tok("primvars:displayOpacity");

    // Path tree (indices 0..16):
    // 0: "/"              (child=1, jump=0)
    // 1: "/Tri"           (child=2, sibling=9 -> jump=8)
    // 2: "/Tri.points"    (sib=3, -2)
    // 3: "/Tri.faceVertexCounts" (sib=4, -2)
    // 4: "/Tri.faceVertexIndices" (sib=5, -2)
    // 5: "/Tri.xformOp:transform" (sib=6, -2)
    // 6: "/Tri.xformOpOrder" (sib=7, -2)
    // 7: "/Tri.material:binding" (sib=8, -2)
    // 8: "/Tri.primvars:displayOpacity" (leaf, -1)
    // 9: "/Mat"           (child=10, jump=0)
    // 10: "/Mat.outputs:surface" (sib=11, -2)
    // 11: "/Mat/PBR"      (child=12, jump=0)
    // 12: "/Mat/PBR.info:id" (sib=13, -2)
    // 13: "/Mat/PBR.inputs:diffuseColor" (sib=14, -2)
    // 14: "/Mat/PBR.inputs:roughness" (sib=15, -2)
    // 15: "/Mat/PBR.outputs:surface" (leaf, -1)
    b.paths = vec![
        (0, t_empty as i32, 0),
        (1, t_mesh as i32, 8),
        (2, -(t_pts as i32), -2),
        (3, -(t_fvc as i32), -2),
        (4, -(t_fvi as i32), -2),
        (5, -(t_xform as i32), -2),
        (6, -(t_xord as i32), -2),
        (7, -(t_bind as i32), -2),
        (8, -(t_opac as i32), -1),
        (9, t_mat as i32, 0),
        (10, -(t_surf as i32), -2),
        (11, t_shd as i32, 0),
        (12, -(t_id as i32), -2),
        (13, -(t_diff as i32), -2),
        (14, -(t_rough as i32), -2),
        (15, -(t_surf as i32), -1),
    ];

    // Write PathListOp helper: explicit single path index.
    let write_path_list_op = |cb: &mut CrateBuilder, path_idx: u32| -> u64 {
        let off = cb.buf.len() as u64;
        cb.buf.push(0x01 | 0x02); // IsExplicit | HasExplicitItems
        cb.buf.extend_from_slice(&1u64.to_le_bytes());
        cb.buf.extend_from_slice(&path_idx.to_le_bytes());
        CrateBuilder::rep_external(34, off, false, false)
    };

    // Write compressed float `'i'` (all-integral) array.
    let write_compressed_float_i = |cb: &mut CrateBuilder, vals: &[i32]| -> u64 {
        let off = cb.buf.len() as u64;
        cb.buf.extend_from_slice(&(vals.len() as u64).to_le_bytes());
        cb.buf.push(b'i');
        let comp = encode_compressed_i32s(vals);
        cb.buf.extend_from_slice(&(comp.len() as u64).to_le_bytes());
        cb.buf.extend_from_slice(&comp);
        CrateBuilder::rep_external(8, off, true, true)
    };

    let f_mpu = b.add_field(
        "metersPerUnit",
        CrateBuilder::rep_inlined(9, 1.0f32.to_bits() as u64),
    );
    let fs_root = b.add_fieldset(&[f_mpu]);

    let f_def = b.add_field("specifier", CrateBuilder::rep_inlined(42, 0));
    let t_mesh_ty = b.tok("Mesh");
    let f_tmesh = b.add_field("typeName", CrateBuilder::rep_inlined(11, t_mesh_ty as u64));
    let fs_tri = b.add_fieldset(&[f_def, f_tmesh]);

    let rep_pts = b.write_vec3f_array(&[[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
    let fs_pts = b.add_single_fieldset("default", rep_pts);
    let rep_fvc = b.write_compressed_i32_array(&[3]);
    let fs_fvc = b.add_single_fieldset("default", rep_fvc);
    let rep_fvi = b.write_compressed_i32_array(&[0, 1, 2]);
    let fs_fvi = b.add_single_fieldset("default", rep_fvi);

    // Inlined diagonal Matrix4d: diag(2, 3, 4, 1) packed as 4 signed bytes!
    let diag_payload = 2u64 | (3u64 << 8) | (4u64 << 16) | (1u64 << 24);
    let fs_xform = b.add_single_fieldset("default", CrateBuilder::rep_inlined(15, diag_payload));
    let rep_xord = b.write_token_array(&["xformOp:transform"]);
    let fs_xord = b.add_single_fieldset("default", rep_xord);

    let rep_bind = write_path_list_op(&mut b, 9); // -> /Mat
    let fs_bind = b.add_single_fieldset("targetPaths", rep_bind);

    let rep_opac = write_compressed_float_i(&mut b, &[1]);
    let fs_opac = b.add_single_fieldset("default", rep_opac);

    let t_mat_ty = b.tok("Material");
    let f_tmat = b.add_field("typeName", CrateBuilder::rep_inlined(11, t_mat_ty as u64));
    let fs_mat = b.add_fieldset(&[f_def, f_tmat]);
    let rep_conn = write_path_list_op(&mut b, 15); // -> /Mat/PBR.outputs:surface
    let fs_surf = b.add_single_fieldset("connectionPaths", rep_conn);

    let t_shd_ty = b.tok("Shader");
    let f_tshd = b.add_field("typeName", CrateBuilder::rep_inlined(11, t_shd_ty as u64));
    let fs_shd = b.add_fieldset(&[f_def, f_tshd]);
    let t_ps = b.tok("UsdPreviewSurface");
    let fs_id = b.add_single_fieldset("default", CrateBuilder::rep_inlined(11, t_ps as u64));
    let rep_diff = b.write_vec3f([0.25, 0.5, 0.75]);
    let fs_diff = b.add_single_fieldset("default", rep_diff);
    let fs_rough = b.add_single_fieldset(
        "default",
        CrateBuilder::rep_inlined(8, 0.35f32.to_bits() as u64),
    );
    let fs_empty = b.add_fieldset(&[]);

    b.specs = vec![
        (0, fs_root, 7),
        (1, fs_tri, 6),
        (2, fs_pts, 1),
        (3, fs_fvc, 1),
        (4, fs_fvi, 1),
        (5, fs_xform, 1),
        (6, fs_xord, 1),
        (7, fs_bind, 8), // Relationship
        (8, fs_opac, 1),
        (9, fs_mat, 6),
        (10, fs_surf, 1),
        (11, fs_shd, 6),
        (12, fs_id, 1),
        (13, fs_diff, 1),
        (14, fs_rough, 1),
        (15, fs_empty, 1),
    ];

    let bytes = b.finish();
    let scene = parse_bytes(&bytes, None).unwrap();
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.materials.len(), 1);

    let tri = &scene.meshes[0];
    // Inlined diagonal Matrix4d(2, 3, 4, 1) scaled (1, 1, 0) -> (2, 3, 0).
    assert!(
        approx_vec3(tri.positions[2], [2.0, 3.0, 0.0], 1e-4),
        "p2={:?}",
        tri.positions[2]
    );
    assert!(approx(tri.display_opacity.unwrap(), 1.0, 1e-5));
    let mat = &scene.materials[tri.material_index.unwrap()];
    assert!(approx_vec3(mat.diffuse_color, [0.25, 0.5, 0.75], 1e-5));
    assert!(approx(mat.roughness, 0.35, 1e-5));
}
