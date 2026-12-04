//! Authored Lantern scene shared by the native preview and capture probe.
mod floor;

pub use floor::StudioFloor;

use aether_render::{
    Camera, ClearColor, HdrEnvironment, IndexedMaterial, IndexedMesh, MeshInstance,
    OpaqueBaseColor, PbrTextureSet, RgbaMap, TangentNormalMap, TemporalInstance, Vertex,
};
use glam::{Mat4, Vec3};
use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
use serde_json::{json, Value};
use std::{
    collections::{hash_map::Entry, HashMap},
    error::Error,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

const MANIFEST: &str = "scenes/photoreal_studio.json";
const LANTERN_URL: &str = "/scenes/photoreal-studio/Lantern.glb";
const STUDIO_HDR_URL: &str = "/scenes/photoreal-studio/studio_small_08_2k.hdr";
pub const STUDIO_EXTENT: [u32; 2] = [1280, 720];
type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct StudioScene {
    pub geometry: IndexedMesh,
    pub floor: StudioFloor,
    pub instance: TemporalInstance,
    pub camera: Camera,
    pub clear: ClearColor,
    pub environment_intensity: f32,
    panorama_extent: [u32; 2],
    panorama: Vec<[f32; 3]>,
    primitive_count: usize,
    texcoords: Vec<[f32; 2]>,
    images: HashMap<usize, (Vec<u8>, [u32; 2])>,
    texture_ids: [Option<usize>; 4],
    tangents: Vec<[f32; 4]>,
    normal_scale: f32,
}

impl StudioScene {
    pub fn default_asset_root() -> std::io::Result<PathBuf> {
        let packaged = std::env::current_exe()?.with_file_name("assets");
        if packaged.is_dir() {
            return Ok(packaged);
        }
        Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public"))
    }

    pub fn load(asset_root: &Path) -> Result<Self> {
        let path = asset_root.join(MANIFEST);
        let manifest: Value = serde_json::from_slice(&read_asset(&path)?)?;
        let studio = &manifest["studio"];
        let environment = &studio["environment"];
        let floor = StudioFloor::load(asset_root, &environment["ground"])?;
        if environment["hdri"] != STUDIO_HDR_URL {
            return Err("the studio manifest must point to the bundled HDR panorama".into());
        }
        let environment_intensity: f32 = serde_json::from_value(environment["intensity"].clone())?;
        if !environment_intensity.is_finite() || environment_intensity < 0.0 {
            return Err("invalid studio environment intensity".into());
        }
        let (panorama_extent, panorama) =
            decode_panorama(&asset_root.join(STUDIO_HDR_URL.trim_start_matches('/')))?;
        if studio["model"]["url"] != LANTERN_URL {
            return Err("the studio manifest must point to the bundled Lantern GLB".into());
        }
        let translation = Vec3::from_array(serde_json::from_value(
            studio["model"]["translation"].clone(),
        )?);
        let scale: f32 = serde_json::from_value(studio["model"]["scale"].clone())?;
        if !translation.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return Err("invalid studio model transform".into());
        }
        let world = Mat4::from_translation(translation) * Mat4::from_scale(Vec3::splat(scale));
        let path = asset_root.join(LANTERN_URL.trim_start_matches('/'));
        let asset = gltf::Gltf::from_slice(&read_asset(&path)?)?;
        let blob = asset
            .blob
            .as_deref()
            .ok_or("expected a GLB binary buffer")?;

        let mut geometry = IndexedMesh {
            vertices: Vec::new(),
            indices: Vec::new(),
            emission: [0.0; 3],
        };
        let mut texcoords = Vec::new();
        let mut tangents = Vec::new();
        let mut material = None::<gltf::Material<'_>>;
        let mut primitive_count = 0;
        let scene = asset
            .default_scene()
            .ok_or("missing default Lantern scene")?;
        let mut nodes: Vec<_> = scene.nodes().map(|node| (node, world)).collect();
        nodes.reverse();
        while let Some((node, parent)) = nodes.pop() {
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            let start = nodes.len();
            nodes.extend(node.children().map(|child| (child, world)));
            nodes[start..].reverse();
            let Some(mesh) = node.mesh() else { continue };
            let determinant = world.determinant();
            if !determinant.is_finite() || determinant == 0.0 {
                return Err("invalid Lantern node transform".into());
            }
            let normal = world.inverse().transpose();
            for primitive in mesh.primitives() {
                let props = primitive.material();
                if primitive.mode() != gltf::mesh::Mode::Triangles
                    || props.alpha_mode() != gltf::material::AlphaMode::Opaque
                    || props.double_sided()
                {
                    return Err("expected opaque, single-sided Lantern triangles".into());
                }
                if material
                    .as_ref()
                    .is_some_and(|first| first.index() != props.index())
                {
                    return Err("expected all Lantern primitives to share a material".into());
                }
                let color = props
                    .pbr_metallic_roughness()
                    .base_color_texture()
                    .ok_or("missing Lantern base-color map")?;
                let uv = color.tex_coord();
                let normal_map = props.normal_texture();
                if normal_map.as_ref().is_some_and(|map| map.tex_coord() != uv) {
                    return Err("the native studio normal map requires the shared UV set".into());
                }
                for map in [
                    props.pbr_metallic_roughness().metallic_roughness_texture(),
                    props.emissive_texture(),
                ]
                .into_iter()
                .flatten()
                {
                    if map.tex_coord() != uv {
                        return Err(
                            "the native studio material requires one shared texture coordinate set"
                                .into(),
                        );
                    }
                }
                let read = primitive.reader(|buffer| (buffer.index() == 0).then_some(blob));
                let positions = read.read_positions().ok_or("missing Lantern positions")?;
                let normals = read.read_normals().ok_or("missing Lantern normals")?;
                let uvs = read
                    .read_tex_coords(uv)
                    .ok_or("missing Lantern UVs")?
                    .into_f32();
                let indices = read
                    .read_indices()
                    .ok_or("missing Lantern indices")?
                    .into_u32();
                let vertex_count = u32::try_from(positions.len())?;
                let offset = u32::try_from(geometry.vertices.len())?;
                offset
                    .checked_add(vertex_count)
                    .ok_or("too many Lantern vertices")?;
                if positions.len() != normals.len()
                    || positions.len() != uvs.len()
                    || indices.len() % 3 != 0
                {
                    return Err("invalid Lantern primitive counts".into());
                }

                if normal_map.is_some() {
                    let authored = read.read_tangents().ok_or("missing Lantern tangents")?;
                    if authored.len() != positions.len() {
                        return Err("Lantern tangents do not match its vertices".into());
                    }
                    for [x, y, z, w] in authored {
                        if w.abs() != 1.0 {
                            return Err("invalid Lantern tangent handedness".into());
                        }
                        let tangent = world
                            .transform_vector3(Vec3::new(x, y, z))
                            .try_normalize()
                            .ok_or("invalid Lantern tangent direction")?;
                        tangents.push([tangent.x, tangent.y, tangent.z, w * determinant.signum()]);
                    }
                }
                geometry
                    .vertices
                    .extend(positions.zip(normals).map(|(p, n)| {
                        Vertex {
                            position: world.transform_point3(Vec3::from_array(p)).to_array(),
                            normal: normal
                                .transform_vector3(Vec3::from_array(n))
                                .normalize()
                                .to_array(),
                        }
                    }));
                texcoords.extend(uvs);
                let first_index = geometry.indices.len();
                for index in indices {
                    if index >= vertex_count {
                        return Err("Lantern index falls outside its primitive".into());
                    }
                    geometry.indices.push(index + offset);
                }
                if determinant < 0.0 {
                    for triangle in geometry.indices[first_index..].as_chunks_mut::<3>().0 {
                        triangle.swap(1, 2);
                    }
                }
                primitive_count += 1;
                material = Some(props);
            }
        }
        let material = material.ok_or("missing Lantern primitives")?;
        let pbr = material.pbr_metallic_roughness();
        let normal_map = material.normal_texture();
        let normal_scale = normal_map.as_ref().map_or(1.0, |map| map.scale());
        if !normal_scale.is_finite() {
            return Err("invalid Lantern normal scale".into());
        }
        let mut images = HashMap::new();
        let mut texture_ids = [None; 4];
        for (slot, texture) in [
            pbr.base_color_texture().map(|info| info.texture()),
            pbr.metallic_roughness_texture().map(|info| info.texture()),
            material.emissive_texture().map(|info| info.texture()),
            normal_map.map(|info| info.texture()),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(texture) = texture {
                if texture.sampler().index().is_some() {
                    return Err("the fixture requires the default glTF sampler".into());
                }
                let index = texture.source().index();
                if let Entry::Vacant(entry) = images.entry(index) {
                    entry.insert(decode_texture(texture, blob)?);
                }
                texture_ids[slot] = Some(index);
            }
        }
        geometry.emission = material.emissive_factor();
        let [r, g, b, _] = pbr.base_color_factor();
        Ok(Self {
            geometry,
            floor,
            instance: TemporalInstance {
                id: 1,
                mesh: MeshInstance {
                    position: [0.0; 3],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [r, g, b],
                    metallic: pbr.metallic_factor(),
                    roughness: pbr.roughness_factor(),
                },
            },
            camera: Camera {
                eye: serde_json::from_value(studio["camera"]["eye"].clone())?,
                target: serde_json::from_value(studio["camera"]["target"].clone())?,
                fovy_deg: serde_json::from_value(studio["camera"]["fov"].clone())?,
                zfar: 400.0,
                ..Camera::default()
            },
            clear: srgb_clear(
                studio["environment"]["background"]
                    .as_str()
                    .ok_or("missing studio background")?,
            )?,
            environment_intensity,
            panorama_extent,
            panorama,
            primitive_count,
            texcoords,
            images,
            texture_ids,
            tangents,
            normal_scale,
        })
    }

    pub fn hdr_environment(&self) -> HdrEnvironment<'_> {
        let [width, height] = self.panorama_extent;
        HdrEnvironment {
            width,
            height,
            rgb: &self.panorama,
        }
    }

    pub fn base_color(&self) -> OpaqueBaseColor<'_> {
        let map = self
            .material_textures()
            .base_color
            .expect("Lantern base color is required");
        OpaqueBaseColor {
            texcoords: &self.texcoords,
            width: map.width,
            height: map.height,
            rgba: map.rgba,
        }
    }

    pub fn material_textures(&self) -> PbrTextureSet<'_> {
        let [base_color, metallic_roughness, emissive, _] =
            self.texture_ids.map(|id| self.texture(id));
        PbrTextureSet {
            texcoords: &self.texcoords,
            base_color,
            metallic_roughness,
            emissive,
        }
    }

    pub fn indexed_material(&self) -> IndexedMaterial<'_> {
        IndexedMaterial {
            textures: self.material_textures(),
            normal_map: self
                .texture(self.texture_ids[3])
                .map(|map| TangentNormalMap {
                    map,
                    tangents: &self.tangents,
                    scale: self.normal_scale,
                }),
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        }
    }

    fn texture(&self, id: Option<usize>) -> Option<RgbaMap<'_>> {
        id.map(|id| {
            let (rgba, [width, height]) = &self.images[&id];
            RgbaMap {
                width: *width,
                height: *height,
                rgba,
            }
        })
    }

    pub fn geometry_receipt(&self) -> Value {
        json!({
            "asset": LANTERN_URL,
            "authored_primitives": self.primitive_count,
            "indexed_draws": 1,
            "floor": self.floor.receipt(),
            "base_color_slot_count": 1,
            "metallic_roughness_slot_count": usize::from(self.texture_ids[1].is_some()),
            "emissive_slot_count": usize::from(self.texture_ids[2].is_some()),
            "normal_slot_count": usize::from(self.texture_ids[3].is_some()),
            "normal_scale": self.normal_scale,
            "tangent_vertices": self.tangents.len(),
            "decoded_images": self.images.len(),
            "environment": { "radiance_source": STUDIO_HDR_URL, "extent": self.panorama_extent,
                "intensity": self.environment_intensity },
            "srgb_texture_size": [self.base_color().width, self.base_color().height],
            "vertices": self.geometry.vertices.len(),
            "triangles": self.geometry.indices.len() / 3,
            "camera": {
                "eye": self.camera.eye, "target": self.camera.target, "fovy_deg": self.camera.fovy_deg,
                "near": self.camera.znear, "far": self.camera.zfar,
            },
        })
    }
}

fn read_asset(path: &Path) -> std::io::Result<Vec<u8>> {
    fs::read(path).map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}

fn decode_panorama(path: &Path) -> Result<([u32; 2], Vec<[f32; 3]>)> {
    let decoder = HdrDecoder::new(Cursor::new(read_asset(path)?))?;
    let (width, height) = decoder.dimensions();
    if height == 0
        || height > 2048
        || width != 2 * height
        || decoder.color_type() != ColorType::Rgb32F
    {
        return Err(
            "Studio requires a 2:1 linear Radiance RGB panorama up to 4096 pixels wide".into(),
        );
    }
    let mut rgb = vec![[0.0; 3]; width as usize * height as usize];
    decoder.read_image(bytemuck::cast_slice_mut(&mut rgb))?;
    Ok(([width, height], rgb))
}

fn decode_texture(texture: gltf::Texture<'_>, blob: &[u8]) -> Result<(Vec<u8>, [u32; 2])> {
    let gltf::image::Source::View {
        view,
        mime_type: "image/png",
    } = texture.source().source()
    else {
        return Err("expected the embedded Lantern base-color PNG".into());
    };
    if view.buffer().index() != 0 {
        return Err("expected a base-color PNG in GLB buffer zero".into());
    }
    let end = view
        .offset()
        .checked_add(view.length())
        .ok_or("Lantern image view overflows")?;
    let bytes = blob
        .get(view.offset()..end)
        .ok_or("invalid Lantern image view")?;
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut image = decoder.read_info()?;
    let (lw, lh) = {
        let info = image.info();
        (info.width, info.height)
    };
    crate::asset_import::validate_image_dimensions("Lantern PNG", lw, lh, 4)?;
    let out_buf_size = image.output_buffer_size();
    if out_buf_size > crate::asset_import::MAX_DECODED_IMAGE_BYTES {
        return Err("Lantern PNG exceeds decoded buffer cap".into());
    }
    let mut decoded = vec![0; out_buf_size];
    let info = image.next_frame(&mut decoded)?;
    decoded.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => decoded,
        png::ColorType::Rgb => decoded
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        _ => return Err("expected RGB or RGBA Lantern base-color data".into()),
    };
    Ok((rgba, [info.width, info.height]))
}

fn srgb_clear(hex: &str) -> Result<ClearColor> {
    if hex.len() != 7 || !hex.starts_with('#') {
        return Err("expected six-digit studio background color".into());
    }
    let rgb = u32::from_str_radix(&hex[1..], 16)?;
    let [r, g, b] = [16, 8, 0].map(|shift| {
        let srgb = f64::from((rgb >> shift) & 255) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    });
    Ok(ClearColor { r, g, b, a: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lantern_parts_keep_authored_transforms_and_share_the_color_map() -> Result<()> {
        let scene = StudioScene::load(&StudioScene::default_asset_root()?)?;
        assert_eq!(scene.primitive_count, 3);
        assert_eq!(scene.geometry.vertices.len(), 4145);
        assert_eq!(scene.geometry.indices.len(), 16182);
        assert_eq!(scene.geometry.vertices.len(), scene.texcoords.len());
        assert!(scene.texcoords.windows(2).any(|uv| uv[0] != uv[1]));
        assert_eq!(scene.images.len(), 4);
        let normals = scene.indexed_material().normal_map.unwrap();
        assert_eq!(normals.tangents.len(), scene.geometry.vertices.len());
        assert_eq!(normals.scale, 1.0);
        assert!(normals
            .map
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != [128, 128, 255]));
        assert!(normals
            .tangents
            .iter()
            .zip(&scene.geometry.vertices)
            .all(|(t, v)| {
                let tangent = Vec3::new(t[0], t[1], t[2]);
                t[3].abs() == 1.0
                    && (tangent.length() - 1.0).abs() < 0.0001
                    && tangent.dot(Vec3::from_array(v.normal)).abs() < 0.001
            }));
        assert_eq!(scene.panorama_extent, [2048, 1024]);
        assert_eq!(scene.environment_intensity, 1.0);
        assert!(scene.panorama.iter().flatten().any(|value| *value > 1.0));
        let maps = scene.material_textures();
        let base = maps.base_color.unwrap();
        assert_eq!([base.width, base.height], [2048, 2048]);
        assert!(base.rgba.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
        assert!(maps.metallic_roughness.is_some() && maps.emissive.is_some());
        assert_eq!(scene.geometry.emission, [1.0; 3]);
        for (vertex_offset, index_start, index_end, expected) in [
            (0, 0, 2616, [-0.2498156, 0.0664309, -0.2089629]),
            (926, 2616, 6360, [0.6871821, 2.5634368, 0.0]),
            (1682, 6360, 16182, [0.6814753, 2.4259377, 0.0]),
        ] {
            assert!(scene.geometry.indices[index_start..index_end]
                .iter()
                .all(|i| *i >= vertex_offset));
            let world = scene.geometry.vertices[vertex_offset as usize].position;
            assert!(Vec3::from_array(world).abs_diff_eq(Vec3::from_array(expected), 0.00001));
        }
        Ok(())
    }
}
