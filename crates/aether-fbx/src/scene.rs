//! DOM to scene: geometry, materials, skin, and sampled animation.

use std::collections::HashMap;

use glam::{Mat3, Mat4, Vec3};

use crate::binary::{child_f64s, child_i32s, child_i64s, child_string, fbx_name, Node, Prop};
use crate::xform::{
    basis, convert_dir, convert_matrix, convert_point, converted_local, decompose,
    geometric_matrix, inherit_mul, mat_from_fbx, safe_inverse, Basis, Xform, FBX_TICKS_PER_SECOND,
};
use crate::{
    FbxChannel, FbxClip, FbxCluster, FbxError, FbxGeometry, FbxJoint, FbxMaterial, FbxModel,
    FbxSample, FbxScene, FbxSkin, FbxTexture, FbxUvSet,
};

struct ModelBuild {
    model: FbxModel,
    src: Xform,
}

struct MeshSrc<'a> {
    id: i64,
    name: String,
    node: &'a Node,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Model,
    Geo,
    Mat,
    Tex,
    Video,
    Skin,
    Cluster,
    Stack,
    Layer,
    CNode,
    Curve,
}

struct Link {
    op: bool,
    a: i64,
    b: i64,
    prop: Option<String>,
}

#[derive(Clone)]
struct ClusterSrc {
    id: i64,
    bone_id: i64,
    skin_id: i64,
    indices: Vec<i32>,
    weights: Vec<f64>,
    transform: Mat4,
    transform_link: Mat4,
}

#[derive(Clone)]
struct SkinSrc {
    id: i64,
    geometry_id: i64,
}

struct CurveSrc {
    times: Vec<f64>,
    values: Vec<f32>,
    step: bool,
}

#[derive(Clone, Copy)]
struct AnimTarget {
    model: i64,
    prop: u8,
}

pub(crate) fn build(version: u32, roots: &[Node]) -> Result<FbxScene, FbxError> {
    let (unit, up, sign) = read_settings(roots);
    let axes = basis(unit, up, sign);
    let objects = roots.iter().find(|n| n.name == "Objects");
    let indexed = index_objects(objects)?;
    let links = read_links(roots);
    let mut models = indexed.models;
    link_models(&mut models, &links, &indexed.kind_of);
    for model in &mut models {
        apply_basis(&mut model.model, &model.src, &axes);
    }
    attach_ids(&mut models, &links, &indexed.kind_of);
    let materials = build_materials(
        &indexed.mats,
        &indexed.texs,
        &indexed.videos,
        &links,
        &indexed.kind_of,
    );
    let textures = build_textures(&indexed.texs, &indexed.videos, &links, &indexed.kind_of);
    let skin_rows = attach_skins(&indexed.skins, &indexed.clusters, &links, &indexed.kind_of);
    let worlds = source_worlds(&models, &axes);
    let joints = build_joints(&models, &skin_rows, &worlds);
    let joint_of: HashMap<i64, usize> = joints.iter().enumerate().map(|(i, j)| (j.id, i)).collect();
    let geometries = build_geometries(
        &indexed.geos,
        &models,
        &skin_rows,
        &joint_of,
        &links,
        &indexed.kind_of,
        &axes,
    )?;
    let clips = build_clips(
        &indexed.stacks,
        &indexed.curves,
        &links,
        &indexed.kind_of,
        &models,
        &axes,
    )?;
    let skins_out = skin_rows_to_public(&skin_rows, &axes);
    let mut notes = Vec::new();
    if (axes.meters_per_unit - 1.0).abs() > 1e-6 {
        notes.push("fbx_unit_cm_to_m".into());
    }
    if up == 2 {
        notes.push("fbx_up_z_to_y".into());
    } else if up == 0 {
        notes.push("fbx_up_x_to_y".into());
    }
    if sign < 0 {
        notes.push("fbx_up_sign_negative".into());
    }
    Ok(FbxScene {
        version,
        unit_scale_factor: unit,
        up_axis: up,
        up_axis_sign: sign,
        meters_per_unit: axes.meters_per_unit,
        nodes: models.into_iter().map(|m| m.model).collect(),
        geometries,
        materials,
        textures,
        skins: skins_out,
        joints,
        clips,
        notes,
    })
}

fn bad(message: &'static str) -> FbxError {
    FbxError::Corrupt { offset: 0, message }
}

fn read_settings(roots: &[Node]) -> (f64, i32, i32) {
    let mut unit = 1.0f64;
    let mut up = 1i32;
    let mut sign = 1i32;
    let Some(settings) = roots.iter().find(|n| n.name == "GlobalSettings") else {
        return (unit, up, sign);
    };
    for_each_p(settings, |name, props| match name {
        "UnitScaleFactor" => {
            if let Some(v) = last_f64(props) {
                if v.is_finite() && v > 0.0 {
                    unit = v;
                }
            }
        }
        "UpAxis" => {
            if let Some(v) = last_i64(props) {
                up = v.clamp(0, 2) as i32;
            }
        }
        "UpAxisSign" => {
            if let Some(v) = last_i64(props) {
                sign = if v < 0 { -1 } else { 1 };
            }
        }
        _ => {}
    });
    (unit, up, sign)
}

fn for_each_p(node: &Node, mut f: impl FnMut(&str, &[Prop])) {
    let Some(block) = node.child("Properties70") else {
        return;
    };
    for p in block.children_named("P") {
        let Some(name) = p.props.first().and_then(prop_name) else {
            continue;
        };
        f(&name, &p.props);
    }
}

fn prop_name(p: &Prop) -> Option<String> {
    match p {
        Prop::Bytes(b) => Some(fbx_name(b)),
        _ => None,
    }
}

fn last_f64(props: &[Prop]) -> Option<f64> {
    props.iter().filter_map(Prop::as_f64).next_back()
}

fn last_i64(props: &[Prop]) -> Option<i64> {
    props.iter().filter_map(Prop::as_i64).next_back()
}

fn last3(props: &[Prop]) -> [f64; 3] {
    let nums: Vec<f64> = props.iter().filter_map(Prop::as_f64).collect();
    if nums.len() < 3 {
        return [0.0; 3];
    }
    let n = nums.len();
    [nums[n - 3], nums[n - 2], nums[n - 1]]
}

struct Indexed<'a> {
    models: Vec<ModelBuild>,
    geos: Vec<MeshSrc<'a>>,
    mats: Vec<MeshSrc<'a>>,
    texs: Vec<MeshSrc<'a>>,
    videos: Vec<MeshSrc<'a>>,
    skins: Vec<SkinSrc>,
    clusters: Vec<ClusterSrc>,
    stacks: Vec<MeshSrc<'a>>,
    curves: Vec<(i64, CurveSrc)>,
    kind_of: HashMap<i64, Kind>,
}

fn index_objects(objects: Option<&Node>) -> Result<Indexed<'_>, FbxError> {
    let mut models = Vec::new();
    let mut geos = Vec::new();
    let mut mats = Vec::new();
    let mut texs = Vec::new();
    let mut videos = Vec::new();
    let mut skins = Vec::new();
    let mut clusters = Vec::new();
    let mut stacks = Vec::new();
    let mut curves = Vec::new();
    let mut kind_of = HashMap::new();
    let Some(objects) = objects else {
        return Ok(Indexed {
            models,
            geos,
            mats,
            texs,
            videos,
            skins,
            clusters,
            stacks,
            curves,
            kind_of,
        });
    };
    for node in &objects.children {
        let Some(id) = node.props.first().and_then(Prop::as_i64) else {
            continue;
        };
        let name = node.props.get(1).and_then(prop_name).unwrap_or_default();
        let class = node
            .props
            .get(2)
            .and_then(Prop::as_string)
            .unwrap_or_default();
        let rec = MeshSrc { id, name, node };
        let kind = match node.name.as_str() {
            "Model" => {
                let src = xform_from(node);
                let mut model = FbxModel::new(id, rec.name.clone(), class);
                fill_model_xform(&mut model, &src);
                models.push(ModelBuild { model, src });
                Kind::Model
            }
            "Geometry"
                if class != "Shape"
                    && class != "Nurbs"
                    && class != "NurbsCurve"
                    && class != "NurbsSurface"
                    && class != "Line" =>
            {
                geos.push(rec);
                Kind::Geo
            }
            "Material" => {
                mats.push(rec);
                Kind::Mat
            }
            "Texture" => {
                texs.push(rec);
                Kind::Tex
            }
            "Video" => {
                videos.push(rec);
                Kind::Video
            }
            "Deformer" if class == "Skin" => {
                skins.push(SkinSrc { id, geometry_id: 0 });
                Kind::Skin
            }
            "Deformer" if class == "Cluster" => {
                clusters.push(read_cluster(id, node));
                Kind::Cluster
            }
            "AnimationStack" => {
                stacks.push(rec);
                Kind::Stack
            }
            "AnimationLayer" => Kind::Layer,
            "AnimationCurveNode" => Kind::CNode,
            "AnimationCurve" => {
                if let Some(curve) = read_curve(node)? {
                    curves.push((id, curve));
                }
                Kind::Curve
            }
            _ => continue,
        };
        kind_of.insert(id, kind);
    }
    Ok(Indexed {
        models,
        geos,
        mats,
        texs,
        videos,
        skins,
        clusters,
        stacks,
        curves,
        kind_of,
    })
}

fn xform_from(node: &Node) -> Xform {
    let mut x = Xform::default();
    for_each_p(node, |name, props| match name {
        "Lcl Translation" => x.translation = last3(props),
        "Lcl Rotation" => x.rotation_deg = last3(props),
        "Lcl Scaling" => {
            let s = last3(props);
            if s.iter().any(|v| v.is_finite() && *v != 0.0) {
                x.scale = s;
            }
        }
        "RotationOrder" => x.rotation_order = last_i64(props).unwrap_or(0).clamp(0, 6) as i32,
        "PreRotation" => x.pre_rotation_deg = last3(props),
        "PostRotation" => x.post_rotation_deg = last3(props),
        "RotationOffset" => x.rotation_offset = last3(props),
        "RotationPivot" => x.rotation_pivot = last3(props),
        "ScalingOffset" => x.scaling_offset = last3(props),
        "ScalingPivot" => x.scaling_pivot = last3(props),
        "GeometricTranslation" => x.geometric_translation = last3(props),
        "GeometricRotation" => x.geometric_rotation_deg = last3(props),
        "InheritType" => {
            x.inherit_type = last_i64(props).unwrap_or(0).clamp(0, 2) as i32;
        }
        "GeometricScaling" => {
            let s = last3(props);
            if s.iter().any(|v| v.is_finite() && *v != 0.0) {
                x.geometric_scale = s;
            }
        }
        _ => {}
    });
    x
}

fn fill_model_xform(model: &mut FbxModel, src: &Xform) {
    // Placeholder until the basis is known. `apply_basis` overwrites the composed TRS.
    model.rotation_order = src.rotation_order;
    model.pre_rotation_deg = src.pre_rotation_deg.map(|v| v as f32);
    model.post_rotation_deg = src.post_rotation_deg.map(|v| v as f32);
}

fn apply_basis(model: &mut FbxModel, src: &Xform, axes: &Basis) {
    let (t, q, s) = decompose(converted_local(src, axes));
    model.translation = t;
    model.rotation = q;
    model.scale = s;
    model.rotation_order = src.rotation_order;
    model.pre_rotation_deg = src.pre_rotation_deg.map(|v| v as f32);
    model.post_rotation_deg = src.post_rotation_deg.map(|v| v as f32);
    model.rotation_offset = convert_point(src.rotation_offset, axes);
    model.rotation_pivot = convert_point(src.rotation_pivot, axes);
    model.scaling_offset = convert_point(src.scaling_offset, axes);
    model.scaling_pivot = convert_point(src.scaling_pivot, axes);
}

fn read_cluster(id: i64, node: &Node) -> ClusterSrc {
    let indices = child_i32s(node, "Indexes")
        .or_else(|| child_i32s(node, "Indices"))
        .unwrap_or_default();
    let weights = child_f64s(node, "Weights").unwrap_or_default();
    let transform = child_f64s(node, "Transform")
        .filter(|v| v.len() >= 16)
        .map(|v| mat_from_fbx(&v))
        .unwrap_or(Mat4::IDENTITY);
    let transform_link = child_f64s(node, "TransformLink")
        .filter(|v| v.len() >= 16)
        .map(|v| mat_from_fbx(&v))
        .unwrap_or(Mat4::IDENTITY);
    ClusterSrc {
        id,
        bone_id: 0,
        skin_id: 0,
        indices,
        weights,
        transform,
        transform_link,
    }
}

fn read_curve(node: &Node) -> Result<Option<CurveSrc>, FbxError> {
    let Some(times_raw) = child_i64s(node, "KeyTime") else {
        return Ok(None);
    };
    let Some(values) = node
        .child("KeyValueFloat")
        .and_then(|n| n.f32_array())
        .map(|v| v.to_vec())
    else {
        return Ok(None);
    };
    if times_raw.len() != values.len() {
        return Err(bad("animation curve key times and values differ in length"));
    }
    let flags = child_i32s(node, "KeyAttrFlags").unwrap_or_default();
    let refs = child_i32s(node, "KeyAttrRefCount").unwrap_or_default();
    let per = expand_flags(&flags, &refs, values.len());
    // shortcut: cubic keys are sampled through their values, ignoring tangent handles.
    let step = !per.is_empty()
        && per
            .iter()
            .all(|flag| flag & 0x2 != 0 && flag & 0x4 == 0 && flag & 0x8 == 0);
    let times = times_raw
        .iter()
        .map(|t| *t as f64 / FBX_TICKS_PER_SECOND)
        .collect();
    Ok(Some(CurveSrc {
        times,
        values,
        step,
    }))
}

fn expand_flags(flags: &[i32], refs: &[i32], n: usize) -> Vec<i32> {
    if n == 0 {
        return Vec::new();
    }
    if flags.is_empty() {
        return vec![0x4; n];
    }
    if refs.is_empty() {
        return (0..n)
            .map(|i| flags.get(i).copied().unwrap_or(0x4))
            .collect();
    }
    let mut out = Vec::with_capacity(n);
    for (flag, count) in flags.iter().zip(refs.iter()) {
        for _ in 0..*count {
            out.push(*flag);
            if out.len() == n {
                return out;
            }
        }
    }
    out.resize(n, 0x4);
    out
}

fn read_links(roots: &[Node]) -> Vec<Link> {
    let Some(block) = roots.iter().find(|n| n.name == "Connections") else {
        return Vec::new();
    };
    let mut links = Vec::new();
    for node in block.children_named("C") {
        let Some(kind) = node.props.first().and_then(Prop::as_string) else {
            continue;
        };
        let Some(a) = node.props.get(1).and_then(Prop::as_i64) else {
            continue;
        };
        let Some(b) = node.props.get(2).and_then(Prop::as_i64) else {
            continue;
        };
        let prop = node.props.get(3).and_then(Prop::as_string);
        links.push(Link {
            op: kind == "OP",
            a,
            b,
            prop,
        });
    }
    links
}

fn link_models(models: &mut [ModelBuild], links: &[Link], kind_of: &HashMap<i64, Kind>) {
    let index: HashMap<i64, usize> = models
        .iter()
        .enumerate()
        .map(|(i, m)| (m.model.id, i))
        .collect();
    for link in links {
        if link.op
            || kind_of.get(&link.a) != Some(&Kind::Model)
            || kind_of.get(&link.b) != Some(&Kind::Model)
        {
            continue;
        }
        let (Some(&child), Some(&parent)) = (index.get(&link.a), index.get(&link.b)) else {
            continue;
        };
        if child != parent && models[child].model.parent.is_none() {
            models[child].model.parent = Some(parent);
        }
    }
}

fn other_id(link: &Link, id: i64) -> Option<i64> {
    if link.a == id {
        Some(link.b)
    } else if link.b == id {
        Some(link.a)
    } else {
        None
    }
}

fn linked(links: &[Link], id: i64, kind_of: &HashMap<i64, Kind>, want: Kind) -> Vec<i64> {
    let mut out = Vec::new();
    for link in links {
        let Some(other) = other_id(link, id) else {
            continue;
        };
        if kind_of.get(&other) == Some(&want) && !out.contains(&other) {
            out.push(other);
        }
    }
    out
}

fn build_textures(
    texs: &[MeshSrc<'_>],
    videos: &[MeshSrc<'_>],
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
) -> Vec<FbxTexture> {
    let mut out = Vec::new();
    for tex in texs {
        let (file_name, relative) = file_names(tex.node);
        let (file_name, relative) = if file_name.is_empty() && relative.is_empty() {
            let video = linked(links, tex.id, kind_of, Kind::Video);
            videos
                .iter()
                .find(|v| video.contains(&v.id))
                .map(|v| file_names(v.node))
                .unwrap_or((file_name, relative))
        } else {
            (file_name, relative)
        };
        out.push(FbxTexture {
            id: tex.id,
            name: tex.name.clone(),
            file_name,
            relative_file_name: relative,
        });
    }
    for video in videos {
        if out.iter().any(|t| t.id == video.id) {
            continue;
        }
        let (file_name, relative) = file_names(video.node);
        if file_name.is_empty() && relative.is_empty() {
            continue;
        }
        out.push(FbxTexture {
            id: video.id,
            name: video.name.clone(),
            file_name,
            relative_file_name: relative,
        });
    }
    out
}

fn file_names(node: &Node) -> (String, String) {
    let file_name = child_string(node, "FileName")
        .or_else(|| child_string(node, "Filename"))
        .unwrap_or_default();
    let relative = child_string(node, "RelativeFilename").unwrap_or_default();
    (file_name, relative)
}

fn build_materials(
    mats: &[MeshSrc<'_>],
    texs: &[MeshSrc<'_>],
    videos: &[MeshSrc<'_>],
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
) -> Vec<FbxMaterial> {
    mats.iter()
        .map(|mat| {
            let mut color = [0.8f64; 3];
            let mut emissive = [0.0f64; 3];
            let mut spec = [0.0f64; 3];
            let mut shininess = 0.0f64;
            let mut spec_factor = 0.0f64;
            let mut reflection = 0.0f64;
            let mut opacity = 1.0f64;
            let mut saw_opacity = false;
            for_each_p(mat.node, |name, props| match name {
                "DiffuseColor" | "Diffuse" => color = last3(props),
                "EmissiveColor" | "Emissive" => emissive = last3(props),
                "SpecularColor" | "Specular" => spec = last3(props),
                "ShininessExponent" | "Shininess" => {
                    if name == "ShininessExponent" || shininess == 0.0 {
                        shininess = last_f64(props).unwrap_or(0.0);
                    }
                }
                "SpecularFactor" => spec_factor = last_f64(props).unwrap_or(0.0),
                "ReflectionFactor" => reflection = last_f64(props).unwrap_or(0.0),
                "Opacity" => {
                    saw_opacity = true;
                    opacity = last_f64(props).unwrap_or(1.0);
                }
                "TransparencyFactor" if !saw_opacity => {
                    opacity = 1.0 - last_f64(props).unwrap_or(0.0);
                }
                _ => {}
            });
            let shading = child_string(mat.node, "ShadingModel").unwrap_or_else(|| {
                if shininess > 0.0 {
                    "Phong".into()
                } else {
                    "Lambert".into()
                }
            });
            let lambert = shading.eq_ignore_ascii_case("lambert");
            let roughness = if lambert {
                1.0
            } else {
                let s = shininess.max(0.0) as f32;
                (2.0 / (s + 2.0)).sqrt().clamp(0.045, 1.0)
            };
            let lum = (spec[0] * 0.2126 + spec[1] * 0.7152 + spec[2] * 0.0722) as f32;
            let metallic = if lambert {
                0.0
            } else {
                (lum * reflection.max(spec_factor) as f32).clamp(0.0, 1.0)
            };
            let diffuse_texture = diffuse_path(mat.id, texs, videos, links, kind_of);
            FbxMaterial {
                id: mat.id,
                name: mat.name.clone(),
                shading,
                base_color: color.map(|v| v.clamp(0.0, 1.0) as f32),
                emissive: emissive.map(|v| v.max(0.0) as f32),
                metallic,
                roughness,
                opacity: opacity.clamp(0.0, 1.0) as f32,
                diffuse_texture,
            }
        })
        .collect()
}

fn diffuse_path(
    mat_id: i64,
    texs: &[MeshSrc<'_>],
    videos: &[MeshSrc<'_>],
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
) -> Option<String> {
    for link in links {
        let (tex_id, prop) = if link.a == mat_id {
            (link.b, link.prop.as_deref())
        } else if link.b == mat_id {
            (link.a, link.prop.as_deref())
        } else {
            continue;
        };
        if kind_of.get(&tex_id) != Some(&Kind::Tex) && kind_of.get(&tex_id) != Some(&Kind::Video) {
            continue;
        }
        if let Some(prop) = prop {
            if !prop.to_ascii_lowercase().contains("diffuse") && prop != "OP" {
                continue;
            }
        }
        let node = texs
            .iter()
            .chain(videos.iter())
            .find(|t| t.id == tex_id)
            .map(|t| t.node)?;
        let (file_name, relative) = file_names(node);
        let path = if !relative.is_empty() {
            relative
        } else {
            file_name
        };
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

fn attach_ids(models: &mut [ModelBuild], links: &[Link], kind_of: &HashMap<i64, Kind>) {
    for model in models {
        model.model.geometry_id = linked(links, model.model.id, kind_of, Kind::Geo)
            .into_iter()
            .next();
        model.model.material_ids = linked(links, model.model.id, kind_of, Kind::Mat);
    }
}

fn build_geometries(
    geos: &[MeshSrc<'_>],
    models: &[ModelBuild],
    skins: &[(SkinSrc, Vec<ClusterSrc>)],
    joint_of: &HashMap<i64, usize>,
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
    axes: &Basis,
) -> Result<Vec<FbxGeometry>, FbxError> {
    let mut out = Vec::new();
    for geo in geos {
        if let Some(mesh) = read_geometry(geo, models, skins, joint_of, links, kind_of, axes)? {
            out.push(mesh);
        }
    }
    Ok(out)
}

fn attach_skins(
    skins: &[SkinSrc],
    clusters: &[ClusterSrc],
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
) -> Vec<(SkinSrc, Vec<ClusterSrc>)> {
    let mut skins: Vec<SkinSrc> = skins.to_vec();
    let mut clusters: Vec<ClusterSrc> = clusters.to_vec();
    for link in links {
        match (kind_of.get(&link.a), kind_of.get(&link.b)) {
            (Some(Kind::Skin), Some(Kind::Geo)) => set_skin_geo(&mut skins, link.a, link.b),
            (Some(Kind::Geo), Some(Kind::Skin)) => set_skin_geo(&mut skins, link.b, link.a),
            (Some(Kind::Cluster), Some(Kind::Skin)) => {
                set_cluster_skin(&mut clusters, link.a, link.b)
            }
            (Some(Kind::Skin), Some(Kind::Cluster)) => {
                set_cluster_skin(&mut clusters, link.b, link.a)
            }
            (Some(Kind::Model), Some(Kind::Cluster)) => {
                set_cluster_bone(&mut clusters, link.b, link.a)
            }
            (Some(Kind::Cluster), Some(Kind::Model)) => {
                set_cluster_bone(&mut clusters, link.a, link.b)
            }
            _ => {}
        }
    }
    skins
        .into_iter()
        .map(|skin| {
            let owned = clusters
                .iter()
                .filter(|c| c.skin_id == skin.id)
                .cloned()
                .collect();
            (skin, owned)
        })
        .collect()
}

fn set_skin_geo(skins: &mut [SkinSrc], skin_id: i64, geo_id: i64) {
    if let Some(skin) = skins.iter_mut().find(|s| s.id == skin_id) {
        if skin.geometry_id == 0 {
            skin.geometry_id = geo_id;
        }
    }
}

fn set_cluster_skin(clusters: &mut [ClusterSrc], cluster_id: i64, skin_id: i64) {
    if let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) {
        if cluster.skin_id == 0 {
            cluster.skin_id = skin_id;
        }
    }
}

fn set_cluster_bone(clusters: &mut [ClusterSrc], cluster_id: i64, bone_id: i64) {
    if let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) {
        if cluster.bone_id == 0 {
            cluster.bone_id = bone_id;
        }
    }
}

fn read_geometry(
    geo: &MeshSrc<'_>,
    models: &[ModelBuild],
    skins: &[(SkinSrc, Vec<ClusterSrc>)],
    joint_of: &HashMap<i64, usize>,
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
    axes: &Basis,
) -> Result<Option<FbxGeometry>, FbxError> {
    let Some(verts) = child_f64s(geo.node, "Vertices") else {
        return Ok(None);
    };
    if verts.len() % 3 != 0 {
        return Err(bad("vertex array length is not a multiple of 3"));
    }
    let controls = verts.len() / 3;
    if controls == 0 {
        return Ok(None);
    }
    let polys = child_i32s(geo.node, "PolygonVertexIndex").unwrap_or_default();
    if polys.is_empty() {
        return Ok(None);
    }
    let (corners, mut polygons) = read_polygons(&polys, controls)?;
    let model_id = linked(links, geo.id, kind_of, Kind::Model)
        .into_iter()
        .next();
    let model = model_id.and_then(|id| models.iter().find(|m| m.model.id == id));
    let geo_mat = model
        .map(|m| geometric_from(&m.src))
        .unwrap_or(Mat4::IDENTITY);
    let ctrl_pos: Vec<[f64; 3]> = verts
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| {
            let p = geo_mat.transform_point3(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32));
            [f64::from(p.x), f64::from(p.y), f64::from(p.z)]
        })
        .collect();
    apply_poly_materials(geo.node, &mut polygons)?;
    let (tri_corners, tri_mats, poly_mats) = triangulate(&corners, &polygons);
    if tri_corners.is_empty() {
        return Ok(None);
    }
    let positions: Vec<[f32; 3]> = corners
        .iter()
        .map(|&ctrl| convert_point(ctrl_pos[ctrl], axes))
        .collect();
    let normals = read_normals(
        geo.node,
        &corners,
        &polygons,
        &positions,
        &tri_corners,
        axes,
    )?;
    let uv_sets = read_uvs(geo.node, &corners, &polygons)?;
    let tangents = read_tangents(geo.node, &corners, &polygons, &normals, axes)?;
    let indices = tri_corners.iter().map(|i| *i as u32).collect();
    let clusters = skins
        .iter()
        .find(|(s, _)| s.geometry_id == geo.id)
        .map(|(_, c)| c.as_slice())
        .unwrap_or(&[]);
    let (skin_joints, skin_weights) = pack_corners(&corners, controls, clusters, joint_of);
    let mut mesh = FbxGeometry {
        id: geo.id,
        name: geo.name.clone(),
        model_id,
        positions,
        normals,
        indices,
        uv_sets,
        tangents,
        polygon_materials: poly_mats,
        triangle_materials: tri_mats,
        skin_joints,
        skin_weights,
    };
    if mesh.skin_joints.is_empty() {
        // shortcut: hierarchy is rebuilt per mesh; share it if a file has many static meshes.
        let model_index = model_id.and_then(|id| models.iter().position(|m| m.model.id == id));
        let worlds = source_worlds(models, axes);
        let world = model_index
            .map(|index| worlds[index])
            .unwrap_or(Mat4::IDENTITY);
        bake_static_world(&mut mesh, world);
    }
    Ok(Some(mesh))
}

fn bake_static_world(mesh: &mut FbxGeometry, world: Mat4) {
    let normal_mat = Mat3::from_mat4(world).inverse().transpose();
    let linear = Mat3::from_mat4(world);
    if world.determinant() < 0.0 {
        for tri in mesh.indices.as_chunks_mut::<3>().0 {
            tri.swap(1, 2);
        }
    }
    for position in &mut mesh.positions {
        *position = world
            .transform_point3(Vec3::from_array(*position))
            .to_array();
    }
    for normal in &mut mesh.normals {
        let n = normal_mat.mul_vec3(Vec3::from_array(*normal));
        *normal = n.try_normalize().unwrap_or(Vec3::Y).to_array();
    }
    for tangent in &mut mesh.tangents {
        let v = linear
            .mul_vec3(Vec3::new(tangent[0], tangent[1], tangent[2]))
            .try_normalize()
            .unwrap_or(Vec3::X);
        *tangent = [v.x, v.y, v.z, tangent[3]];
    }
}

fn geometric_from(src: &Xform) -> Mat4 {
    geometric_matrix(
        src.geometric_translation,
        src.geometric_rotation_deg,
        src.geometric_scale,
        src.rotation_order,
    )
}

fn pack_corners(
    corners: &[usize],
    nctrl: usize,
    clusters: &[ClusterSrc],
    joint_of: &HashMap<i64, usize>,
) -> (Vec<[u16; 4]>, Vec<[f32; 4]>) {
    if clusters.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut acc = vec![Vec::new(); nctrl];
    for cluster in clusters {
        let Some(&joint) = joint_of.get(&cluster.bone_id) else {
            continue;
        };
        let Ok(joint) = u16::try_from(joint) else {
            continue;
        };
        for (idx, weight) in cluster.indices.iter().zip(cluster.weights.iter()) {
            if *idx < 0 {
                continue;
            }
            let slot = *idx as usize;
            if slot < nctrl && *weight > 0.0 {
                acc[slot].push((joint, *weight as f32));
            }
        }
    }
    let mut ctrl_j = Vec::with_capacity(nctrl);
    let mut ctrl_w = Vec::with_capacity(nctrl);
    let mut any = false;
    for mut inf in acc {
        inf.sort_by(|a, b| b.1.total_cmp(&a.1));
        inf.truncate(4);
        let sum: f32 = inf.iter().map(|(_, w)| *w).sum();
        let mut joints = [0u16; 4];
        let mut weights = [0f32; 4];
        if sum > 1.0e-8 {
            any = true;
            for (k, (joint, weight)) in inf.into_iter().enumerate() {
                joints[k] = joint;
                weights[k] = weight / sum;
            }
        }
        ctrl_j.push(joints);
        ctrl_w.push(weights);
    }
    if !any {
        return (Vec::new(), Vec::new());
    }
    (
        corners.iter().map(|&c| ctrl_j[c]).collect(),
        corners.iter().map(|&c| ctrl_w[c]).collect(),
    )
}

struct Poly {
    start: usize,
    count: usize,
    material: i32,
}

fn read_polygons(indices: &[i32], controls: usize) -> Result<(Vec<usize>, Vec<Poly>), FbxError> {
    let mut corners = Vec::new();
    let mut polys = Vec::new();
    let mut start = 0usize;
    for &raw in indices {
        let end = raw < 0;
        let idx = if end { !raw } else { raw };
        if idx < 0 || idx as usize >= controls {
            return Err(bad("polygon index out of range"));
        }
        corners.push(idx as usize);
        if end {
            polys.push(Poly {
                start,
                count: corners.len() - start,
                material: 0,
            });
            start = corners.len();
        }
    }
    if start != corners.len() {
        return Err(bad("polygon was not closed"));
    }
    Ok((corners, polys))
}

fn apply_poly_materials(node: &Node, polys: &mut [Poly]) -> Result<(), FbxError> {
    let Some(layer) = node.child("LayerElementMaterial") else {
        return Ok(());
    };
    let mapping = child_string(layer, "MappingInformationType").unwrap_or_else(|| "AllSame".into());
    let values = child_i32s(layer, "Materials").unwrap_or_default();
    if values.is_empty() {
        return Ok(());
    }
    match mapping.as_str() {
        "AllSame" => {
            let m = values[0];
            for poly in polys.iter_mut() {
                poly.material = m;
            }
        }
        "ByPolygon" => {
            if values.len() < polys.len() {
                return Err(bad(
                    "material index array is shorter than the polygon count",
                ));
            }
            for (poly, value) in polys.iter_mut().zip(values.iter()) {
                poly.material = *value;
            }
        }
        "ByPolygonVertex" | "ByVertice" | "ByVertex" => {
            for poly in polys.iter_mut() {
                poly.material = values.get(poly.start).copied().unwrap_or(0);
            }
        }
        _ => {}
    }
    Ok(())
}

fn triangulate(corners: &[usize], polys: &[Poly]) -> (Vec<usize>, Vec<i32>, Vec<i32>) {
    let mut tris = Vec::new();
    let mut mats = Vec::new();
    let poly_mats: Vec<i32> = polys.iter().map(|p| p.material).collect();
    for poly in polys {
        if poly.count < 3 {
            continue;
        }
        for k in 1..poly.count - 1 {
            tris.push(poly.start);
            tris.push(poly.start + k);
            tris.push(poly.start + k + 1);
            mats.push(poly.material);
        }
    }
    let _ = corners;
    (tris, mats, poly_mats)
}

struct CornerAt {
    corner: usize,
    ctrl: usize,
    poly: usize,
}

fn read_normals(
    node: &Node,
    corners: &[usize],
    polys: &[Poly],
    positions: &[[f32; 3]],
    tris: &[usize],
    axes: &Basis,
) -> Result<Vec<[f32; 3]>, FbxError> {
    if let Some(layer) = node.child("LayerElementNormal") {
        if let Some(values) = child_f64s(layer, "Normals") {
            let index = child_i32s(layer, "NormalsIndex");
            let mapping = child_string(layer, "MappingInformationType")
                .unwrap_or_else(|| "ByPolygonVertex".into());
            if let Some(raw) = expand_f64(&mapping, &values, index.as_deref(), 3, corners, polys)? {
                return Ok(raw
                    .into_iter()
                    .map(|v| convert_dir([v[0], v[1], v[2]], axes))
                    .collect());
            }
        }
    }
    Ok(smooth_normals(corners, positions, tris))
}

fn smooth_normals(corners: &[usize], positions: &[[f32; 3]], tris: &[usize]) -> Vec<[f32; 3]> {
    let nctrl = corners.iter().copied().max().map(|v| v + 1).unwrap_or(0);
    let mut acc = vec![Vec3::ZERO; nctrl];
    for tri in tris.as_chunks::<3>().0 {
        let a = Vec3::from_array(positions[tri[0]]);
        let b = Vec3::from_array(positions[tri[1]]);
        let c = Vec3::from_array(positions[tri[2]]);
        let n = (b - a).cross(c - a);
        for corner in tri {
            acc[corners[*corner]] += n;
        }
    }
    corners
        .iter()
        .map(|&ctrl| acc[ctrl].try_normalize().unwrap_or(Vec3::Y).to_array())
        .collect()
}

fn read_uvs(node: &Node, corners: &[usize], polys: &[Poly]) -> Result<Vec<FbxUvSet>, FbxError> {
    let mut sets = Vec::new();
    for (ordinal, layer) in node.children_named("LayerElementUV").enumerate() {
        let Some(values) = child_f64s(layer, "UV") else {
            continue;
        };
        let mapping = child_string(layer, "MappingInformationType")
            .unwrap_or_else(|| "ByPolygonVertex".into());
        let index = child_i32s(layer, "UVIndex");
        let Some(raw) = expand_f64(&mapping, &values, index.as_deref(), 2, corners, polys)? else {
            continue;
        };
        let name = child_string(layer, "Name").unwrap_or_else(|| {
            if ordinal == 0 {
                "UVMap".into()
            } else {
                format!("UVMap{ordinal}")
            }
        });
        sets.push(FbxUvSet {
            name,
            coords: raw
                .into_iter()
                .map(|v| [v[0] as f32, v[1] as f32])
                .collect(),
        });
    }
    Ok(sets)
}

fn read_tangents(
    node: &Node,
    corners: &[usize],
    polys: &[Poly],
    normals: &[[f32; 3]],
    axes: &Basis,
) -> Result<Vec<[f32; 4]>, FbxError> {
    let Some(layer) = node.child("LayerElementTangent") else {
        return Ok(Vec::new());
    };
    let Some(values) = child_f64s(layer, "Tangents") else {
        return Ok(Vec::new());
    };
    let mapping =
        child_string(layer, "MappingInformationType").unwrap_or_else(|| "ByPolygonVertex".into());
    let index = child_i32s(layer, "TangentsIndex");
    let Some(raw) = expand_f64(&mapping, &values, index.as_deref(), 3, corners, polys)? else {
        return Ok(Vec::new());
    };
    let bin = node.child("LayerElementBinormal").and_then(|layer| {
        let values = child_f64s(layer, "Binormals")?;
        let mapping = child_string(layer, "MappingInformationType")
            .unwrap_or_else(|| "ByPolygonVertex".into());
        let index = child_i32s(layer, "BinormalsIndex");
        expand_f64(&mapping, &values, index.as_deref(), 3, corners, polys)
            .ok()
            .flatten()
    });
    let mut out = Vec::with_capacity(raw.len());
    for (i, t) in raw.into_iter().enumerate() {
        let tangent = convert_dir([t[0], t[1], t[2]], axes);
        let w = match &bin {
            Some(b) => {
                let n = Vec3::from_array(normals.get(i).copied().unwrap_or(Vec3::Y.to_array()));
                let tv = Vec3::from_array(tangent);
                let bv = Vec3::from_array(convert_dir([b[i][0], b[i][1], b[i][2]], axes));
                if n.cross(tv).dot(bv) < 0.0 {
                    -1.0
                } else {
                    1.0
                }
            }
            None => 1.0,
        };
        out.push([tangent[0], tangent[1], tangent[2], w]);
    }
    Ok(out)
}

fn expand_f64(
    mapping: &str,
    values: &[f64],
    index: Option<&[i32]>,
    stride: usize,
    corners: &[usize],
    polys: &[Poly],
) -> Result<Option<Vec<[f64; 3]>>, FbxError> {
    if stride == 0 || !values.len().is_multiple_of(stride) {
        return Err(bad("layer array length is not a multiple of its stride"));
    }
    let mut out = Vec::with_capacity(corners.len());
    for (poly_i, poly) in polys.iter().enumerate() {
        for k in 0..poly.count {
            let corner = poly.start + k;
            let at = CornerAt {
                corner,
                ctrl: corners[corner],
                poly: poly_i,
            };
            let elem = elem_index(
                mapping,
                index,
                values.len() / stride,
                &at,
                corners.len(),
                polys.len(),
            )?;
            let Some(elem) = elem else {
                return Ok(None);
            };
            let start = elem * stride;
            if start + stride > values.len() {
                return Err(bad("layer index out of range"));
            }
            let mut slot = [0.0; 3];
            let n = stride.min(3);
            slot[..n].copy_from_slice(&values[start..start + n]);
            out.push(slot);
        }
    }
    Ok(Some(out))
}

fn elem_index(
    mapping: &str,
    index: Option<&[i32]>,
    direct_len: usize,
    at: &CornerAt,
    ncorners: usize,
    npoly: usize,
) -> Result<Option<usize>, FbxError> {
    let direct = match mapping {
        "ByPolygonVertex" => at.corner,
        "ByVertice" | "ByVertex" => at.ctrl,
        "ByPolygon" => at.poly,
        "AllSame" => 0,
        _ => return Ok(None),
    };
    let elem = if let Some(index) = index {
        let slot = match mapping {
            "ByPolygonVertex" => at.corner,
            "ByVertice" | "ByVertex" => at.ctrl,
            "ByPolygon" => at.poly,
            _ => 0,
        };
        if slot >= index.len() {
            return Err(bad("layer index array is short"));
        }
        index[slot]
    } else {
        direct as i32
    };
    if elem < 0 || elem as usize >= direct_len {
        return Err(bad("layer index out of range"));
    }
    let _ = (ncorners, npoly);
    Ok(Some(elem as usize))
}

fn skin_rows_to_public(rows: &[(SkinSrc, Vec<ClusterSrc>)], axes: &Basis) -> Vec<FbxSkin> {
    rows.iter()
        .map(|(skin, clusters)| FbxSkin {
            id: skin.id,
            geometry_id: skin.geometry_id,
            clusters: clusters
                .iter()
                .map(|c| FbxCluster {
                    id: c.id,
                    bone_id: c.bone_id,
                    indices: c.indices.iter().map(|i| *i as u32).collect(),
                    weights: c.weights.iter().map(|w| *w as f32).collect(),
                    transform: convert_matrix(c.transform, axes).to_cols_array_2d(),
                    transform_link: convert_matrix(c.transform_link, axes).to_cols_array_2d(),
                })
                .collect(),
        })
        .collect()
}

fn source_worlds(models: &[ModelBuild], axes: &Basis) -> Vec<Mat4> {
    let mut world = vec![None; models.len()];
    for i in 0..models.len() {
        source_world_at(i, models, axes, &mut world, &mut Vec::new());
    }
    world
        .into_iter()
        .map(|m| m.unwrap_or(Mat4::IDENTITY))
        .collect()
}

fn source_world_at(
    i: usize,
    models: &[ModelBuild],
    axes: &Basis,
    world: &mut [Option<Mat4>],
    stack: &mut Vec<usize>,
) {
    if world[i].is_some() {
        return;
    }
    if stack.contains(&i) {
        world[i] = Some(Mat4::IDENTITY);
        return;
    }
    stack.push(i);
    let local = converted_local(&models[i].src, axes);
    let w = match models[i].model.parent {
        Some(p) if p < models.len() && p != i => {
            source_world_at(p, models, axes, world, stack);
            inherit_mul(
                world[p].unwrap_or(Mat4::IDENTITY),
                local,
                models[i].src.inherit_type,
            )
        }
        _ => local,
    };
    world[i] = Some(w);
    stack.pop();
}

fn build_joints(
    models: &[ModelBuild],
    skins: &[(SkinSrc, Vec<ClusterSrc>)],
    worlds: &[Mat4],
) -> Vec<FbxJoint> {
    let models_local: Vec<FbxModel> = models.iter().map(|m| m.model.clone()).collect();
    let bone_ids: Vec<i64> = skins
        .iter()
        .flat_map(|(_, clusters)| clusters.iter().map(|c| c.bone_id))
        .filter(|id| *id != 0)
        .collect();
    let mut include = vec![false; models_local.len()];
    for id in &bone_ids {
        let Some(start) = models_local.iter().position(|m| m.id == *id) else {
            continue;
        };
        let mut idx = Some(start);
        let mut guard = 0;
        while let Some(i) = idx {
            if include[i] || guard > 64 {
                break;
            }
            guard += 1;
            let class = models_local[i].class.as_str();
            let targeted = bone_ids.contains(&models_local[i].id);
            if class == "Mesh" && !targeted {
                idx = models_local[i].parent;
                continue;
            }
            if !targeted && !matches!(class, "LimbNode" | "Root" | "Null" | "Skeleton") {
                idx = models_local[i].parent;
                continue;
            }
            include[i] = true;
            idx = models_local[i].parent;
        }
    }
    let mut order = Vec::new();
    let mut seen = vec![false; models_local.len()];
    for i in 0..models_local.len() {
        if include[i] {
            visit_joint(i, &models_local, &include, &mut seen, &mut order);
        }
    }
    order
        .iter()
        .copied()
        .map(|i| {
            let parent = ancestor_joint(i, &models_local, &include, &order);
            let inv = safe_inverse(worlds[i]).to_cols_array_2d();
            FbxJoint {
                id: models_local[i].id,
                name: models_local[i].name.clone(),
                parent,
                translation: models_local[i].translation,
                rotation: models_local[i].rotation,
                scale: models_local[i].scale,
                inverse_bind: inv,
            }
        })
        .collect()
}

fn visit_joint(
    i: usize,
    models: &[FbxModel],
    include: &[bool],
    seen: &mut [bool],
    order: &mut Vec<usize>,
) {
    if seen[i] {
        return;
    }
    seen[i] = true;
    if let Some(p) = models[i].parent {
        if p < models.len() && include[p] && p != i {
            visit_joint(p, models, include, seen, order);
        }
    }
    order.push(i);
}

fn ancestor_joint(
    i: usize,
    models: &[FbxModel],
    include: &[bool],
    order: &[usize],
) -> Option<usize> {
    let mut idx = models[i].parent;
    let mut guard = 0;
    while let Some(p) = idx {
        if guard > 64 || p >= models.len() {
            return None;
        }
        guard += 1;
        if include[p] {
            return order.iter().position(|slot| *slot == p);
        }
        idx = models[p].parent;
    }
    None
}

fn build_clips(
    stacks: &[MeshSrc<'_>],
    curves: &[(i64, CurveSrc)],
    links: &[Link],
    kind_of: &HashMap<i64, Kind>,
    models: &[ModelBuild],
    axes: &Basis,
) -> Result<Vec<FbxClip>, FbxError> {
    let curve_of: HashMap<i64, &CurveSrc> = curves.iter().map(|(id, c)| (*id, c)).collect();
    let mut clips = Vec::new();
    for stack in stacks {
        let mut start = 0.0f64;
        let mut stop = 0.0f64;
        for_each_p(stack.node, |name, props| match name {
            "LocalStart" => start = last_i64(props).unwrap_or(0) as f64 / FBX_TICKS_PER_SECOND,
            "LocalStop" => stop = last_i64(props).unwrap_or(0) as f64 / FBX_TICKS_PER_SECOND,
            _ => {}
        });
        let layers = linked(links, stack.id, kind_of, Kind::Layer);
        let mut channels: HashMap<(i64, u8), FbxChannel> = HashMap::new();
        for layer_id in layers {
            for cnode_id in linked(links, layer_id, kind_of, Kind::CNode) {
                let Some(target) = curve_target(cnode_id, links, kind_of) else {
                    continue;
                };
                let Some(model) = models.iter().find(|m| m.model.id == target.model) else {
                    continue;
                };
                let ctx = SampleCtx {
                    curves: &curve_of,
                    links,
                    kind_of,
                    src: &model.src,
                    start,
                    stop,
                    axes,
                };
                if let Some(channel) = sample_property(target, cnode_id, &ctx) {
                    channels.insert((target.model, target.prop), channel);
                }
            }
        }
        if channels.is_empty() {
            continue;
        }
        let mut list: Vec<FbxChannel> = channels.into_values().collect();
        list.sort_by_key(|ch| (ch.node_id, prop_ord(&ch.values)));
        let duration = list.iter().map(channel_end).fold(0.0f32, f32::max);
        let duration = if stop > start {
            duration.max((stop - start) as f32)
        } else {
            duration
        };
        clips.push(FbxClip {
            name: stack.name.clone(),
            duration,
            channels: list,
        });
    }
    Ok(clips)
}

fn prop_ord(sample: &FbxSample) -> u8 {
    match sample {
        FbxSample::Translation(_) => 0,
        FbxSample::Rotation(_) => 1,
        FbxSample::Scale(_) => 2,
    }
}

fn channel_end(ch: &FbxChannel) -> f32 {
    ch.times.last().copied().unwrap_or(0.0)
}

fn curve_target(cnode: i64, links: &[Link], kind_of: &HashMap<i64, Kind>) -> Option<AnimTarget> {
    for link in links {
        if !link.op {
            continue;
        }
        let (node, other, prop) = if link.a == cnode {
            (link.a, link.b, link.prop.as_deref())
        } else if link.b == cnode {
            (link.b, link.a, link.prop.as_deref())
        } else {
            continue;
        };
        let _ = node;
        if kind_of.get(&other) != Some(&Kind::Model) {
            continue;
        }
        let prop = prop?;
        let kind = match prop {
            "Lcl Translation" => 0,
            "Lcl Rotation" => 1,
            "Lcl Scaling" | "Lcl Scale" => 2,
            _ => continue,
        };
        return Some(AnimTarget {
            model: other,
            prop: kind,
        });
    }
    None
}

#[derive(Clone, Copy)]
struct SampleCtx<'a> {
    curves: &'a HashMap<i64, &'a CurveSrc>,
    links: &'a [Link],
    kind_of: &'a HashMap<i64, Kind>,
    src: &'a Xform,
    start: f64,
    stop: f64,
    axes: &'a Basis,
}

fn sample_property(target: AnimTarget, cnode: i64, ctx: &SampleCtx<'_>) -> Option<FbxChannel> {
    let SampleCtx {
        curves,
        links,
        kind_of,
        src,
        start,
        stop,
        axes,
    } = *ctx;
    let mut parts: [Option<&CurveSrc>; 3] = [None, None, None];
    for link in links {
        if !link.op {
            continue;
        }
        let (curve_id, node_id, prop) = if kind_of.get(&link.a) == Some(&Kind::Curve) {
            (link.a, link.b, link.prop.as_deref())
        } else if kind_of.get(&link.b) == Some(&Kind::Curve) {
            (link.b, link.a, link.prop.as_deref())
        } else {
            continue;
        };
        if node_id != cnode {
            continue;
        }
        let slot = match prop? {
            "d|X" | "X" => 0,
            "d|Y" | "Y" => 1,
            "d|Z" | "Z" => 2,
            _ => continue,
        };
        parts[slot] = curves.get(&curve_id).copied();
    }
    if parts.iter().all(|p| p.is_none()) {
        return None;
    }
    let mut times = Vec::new();
    for curve in parts.iter().flatten() {
        for t in &curve.times {
            if *t + 1e-9 < start {
                continue;
            }
            if stop > start && *t > stop + 1e-9 {
                continue;
            }
            let rel = *t - start;
            if times.iter().all(|have: &f64| (*have - rel).abs() > 1e-8) {
                times.push(rel);
            }
        }
    }
    if times.is_empty() {
        return None;
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let step = parts.iter().flatten().all(|c| c.step);
    let mut samples_t = Vec::new();
    let mut samples_q = Vec::new();
    let mut samples_s = Vec::new();
    for rel in &times {
        let abs = start + rel;
        let mut x = *src;
        match target.prop {
            0 => {
                x.translation = [
                    sample_axis(parts[0], abs, src.translation[0]),
                    sample_axis(parts[1], abs, src.translation[1]),
                    sample_axis(parts[2], abs, src.translation[2]),
                ];
            }
            1 => {
                x.rotation_deg = [
                    sample_axis(parts[0], abs, src.rotation_deg[0]),
                    sample_axis(parts[1], abs, src.rotation_deg[1]),
                    sample_axis(parts[2], abs, src.rotation_deg[2]),
                ];
            }
            _ => {
                x.scale = [
                    sample_axis(parts[0], abs, src.scale[0]),
                    sample_axis(parts[1], abs, src.scale[1]),
                    sample_axis(parts[2], abs, src.scale[2]),
                ];
            }
        }
        let (t, q, s) = decompose(converted_local(&x, axes));
        samples_t.push(t);
        samples_q.push(q);
        samples_s.push(s);
    }
    let times_f: Vec<f32> = times.iter().map(|t| *t as f32).collect();
    let values = match target.prop {
        0 => FbxSample::Translation(samples_t),
        1 => FbxSample::Rotation(samples_q),
        _ => FbxSample::Scale(samples_s),
    };
    Some(FbxChannel {
        node_id: target.model,
        step,
        times: times_f,
        values,
    })
}

fn sample_axis(curve: Option<&CurveSrc>, t: f64, default: f64) -> f64 {
    let Some(curve) = curve else {
        return default;
    };
    if curve.times.is_empty() || curve.values.is_empty() {
        return default;
    }
    if t <= curve.times[0] {
        return f64::from(curve.values[0]);
    }
    let last = curve.times.len().min(curve.values.len()) - 1;
    if t >= curve.times[last] {
        return f64::from(curve.values[last]);
    }
    let mut i = 0;
    while i < last && curve.times[i + 1] < t {
        i += 1;
    }
    if curve.step {
        return f64::from(curve.values[i]);
    }
    let t0 = curve.times[i];
    let t1 = curve.times[i + 1];
    let u = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
    f64::from(curve.values[i]) * (1.0 - u) + f64::from(curve.values[i + 1]) * u
}
