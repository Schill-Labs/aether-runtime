//! Offscreen validation of the shared Lantern GLB's opaque base color in the native PBR pass.
use aether_render::{Camera, IndexedMesh, MeshInstance, OpaqueBaseColor, Renderer, Vertex};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::{error::Error, fs, io::Cursor, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

struct Fixture {
    geometry: IndexedMesh,
    texcoords: Vec<[f32; 2]>,
    rgba: Vec<u8>,
    size: [u32; 2],
    material: MeshInstance,
    camera: Camera,
}

impl Fixture {
    fn load() -> Result<Self> {
        let public = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public");
        let manifest: Value =
            serde_json::from_slice(&fs::read(public.join("scenes/photoreal_studio.json"))?)?;
        let studio = &manifest["studio"];
        let model = studio["model"]["url"]
            .as_str()
            .ok_or("missing studio model URL")?;
        let asset = gltf::Gltf::from_slice(&fs::read(public.join(model.trim_start_matches('/')))?)?;
        let blob = asset
            .blob
            .as_deref()
            .ok_or("expected a GLB binary buffer")?;
        let root = asset
            .default_scene()
            .and_then(|s| s.nodes().next())
            .ok_or("missing Lantern root")?;
        let node = root
            .children()
            .find(|n| n.mesh().is_some())
            .ok_or("missing Lantern body node")?;
        let mesh = node.mesh().ok_or("missing Lantern body mesh")?;
        let primitive = mesh
            .primitives()
            .next()
            .ok_or("missing Lantern body primitive")?;
        let material = primitive.material();
        if primitive.mode() != gltf::mesh::Mode::Triangles
            || material.alpha_mode() != gltf::material::AlphaMode::Opaque
            || material.double_sided()
        {
            return Err("expected an opaque, single-sided Lantern triangle list".into());
        }
        let pbr = material.pbr_metallic_roughness();
        let color = pbr
            .base_color_texture()
            .ok_or("missing Lantern base-color map")?;
        let texture = color.texture();
        if texture.sampler().index().is_some() {
            return Err("the fixture requires the default glTF sampler".into());
        }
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
        let bytes = blob
            .get(view.offset()..view.offset() + view.length())
            .ok_or("invalid Lantern image view")?;
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut image = decoder.read_info()?;
        let mut decoded = vec![0; image.output_buffer_size()];
        let info = image.next_frame(&mut decoded)?;
        let decoded = &decoded[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => decoded.to_vec(),
            png::ColorType::Rgb => decoded
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            _ => return Err("expected RGB or RGBA Lantern base-color data".into()),
        };

        let read = primitive.reader(|buffer| (buffer.index() == 0).then_some(blob));
        let indices = read
            .read_indices()
            .ok_or("missing Lantern indices")?
            .into_u32()
            .collect();
        let texcoords = read
            .read_tex_coords(color.tex_coord())
            .ok_or("missing Lantern UVs")?
            .into_f32()
            .collect();
        let positions = read.read_positions().ok_or("missing Lantern positions")?;
        let normals = read.read_normals().ok_or("missing Lantern normals")?;
        if positions.len() != normals.len() {
            return Err("Lantern position and normal counts differ".into());
        }

        let scale = studio["model"]["scale"]
            .as_f64()
            .ok_or("missing studio model scale")? as f32;
        if !scale.is_finite() || scale <= 0.0 {
            return Err("invalid studio model scale".into());
        }
        let translation = Vec3::from_array(serde_json::from_value(
            studio["model"]["translation"].clone(),
        )?);
        let model = Mat4::from_translation(translation)
            * Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_cols_array_2d(&root.transform().matrix())
            * Mat4::from_cols_array_2d(&node.transform().matrix());
        let normal = model.inverse().transpose();
        let vertices = positions
            .zip(normals)
            .map(|(p, n)| Vertex {
                position: model.transform_point3(Vec3::from_array(p)).to_array(),
                normal: normal
                    .transform_vector3(Vec3::from_array(n))
                    .normalize()
                    .to_array(),
            })
            .collect();
        let [r, g, b, _] = pbr.base_color_factor();
        Ok(Self {
            geometry: IndexedMesh {
                vertices,
                indices,
                emission: [0.0; 3],
            },
            texcoords,
            rgba,
            size: [info.width, info.height],
            material: MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [r, g, b],
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
            },
            camera: Camera {
                eye: serde_json::from_value(studio["camera"]["eye"].clone())?,
                target: serde_json::from_value(studio["camera"]["target"].clone())?,
                fovy_deg: serde_json::from_value(studio["camera"]["fov"].clone())?,
                ..Camera::default()
            },
        })
    }

    fn base_color(&self) -> OpaqueBaseColor<'_> {
        OpaqueBaseColor {
            texcoords: &self.texcoords,
            width: self.size[0],
            height: self.size[1],
            rgba: &self.rgba,
        }
    }
}

#[test]
fn lantern_fixture_has_embedded_color_and_vertex_uvs() -> Result<()> {
    let fixture = Fixture::load()?;
    assert_eq!(fixture.geometry.vertices.len(), 926);
    assert_eq!(fixture.geometry.vertices.len(), fixture.texcoords.len());
    assert!(fixture.texcoords.windows(2).any(|uv| uv[0] != uv[1]));
    assert!(fixture.rgba.chunks_exact(4).any(|p| p[0] != p[1]));
    Ok(())
}

fn changed_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| {
            a[..3]
                .iter()
                .zip(&b[..3])
                .any(|(&x, &y)| x.abs_diff(y) >= 3)
        })
        .count()
}

fn write_png(path: &Path, rgba: &[u8]) -> Result<()> {
    let mut encoder = png::Encoder::new(fs::File::create(path)?, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}

async fn capture(renderer: &mut Renderer) -> Result<Vec<u8>> {
    if !renderer.frame() {
        return Err("expected a native PBR frame".into());
    }
    let rgba = renderer.capture_rgba().await?;
    assert_eq!(rgba.len(), (WIDTH * HEIGHT * 4) as usize);
    Ok(rgba)
}

async fn run(backend: wgpu::Backends, output: &Path) -> Result<()> {
    let fixture = Fixture::load()?;
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backend;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })
        .await?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err("textured studio evidence requires a hardware adapter".into());
    }
    let mut renderer = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, &adapter, false).await?;
    renderer.set_camera(fixture.camera);
    renderer.set_instances(&[fixture.material]);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    let mesh = std::slice::from_ref(&fixture.geometry);

    renderer.set_indexed_meshes(mesh)?;
    let white = capture(&mut renderer).await?;
    renderer.set_textured_indexed_meshes(mesh, &[None])?;
    let fallback = capture(&mut renderer).await?;
    assert_eq!(
        white, fallback,
        "a missing texture must preserve the legacy material"
    );

    let map = fixture.base_color();
    let missing_uv = OpaqueBaseColor {
        texcoords: &[],
        ..map
    };
    assert!(renderer
        .set_textured_indexed_meshes(mesh, &[Some(missing_uv)])
        .is_err());
    assert_eq!(
        white,
        capture(&mut renderer).await?,
        "invalid UVs must preserve the current draw"
    );

    renderer.set_textured_indexed_meshes(mesh, &[Some(map)])?;
    let textured = capture(&mut renderer).await?;

    let constant_uv = vec![[0.0; 2]; map.texcoords.len()];
    renderer.set_textured_indexed_meshes(
        mesh,
        &[Some(OpaqueBaseColor {
            texcoords: &constant_uv,
            ..map
        })],
    )?;
    let constant = capture(&mut renderer).await?;
    let texture_delta = changed_pixels(&white, &textured);
    let uv_delta = changed_pixels(&constant, &textured);
    assert!(
        texture_delta >= 100 && uv_delta >= 100,
        "expected visible texture and UV variation, got {texture_delta} and {uv_delta} pixels"
    );

    let mut zero_alpha = fixture.rgba.clone();
    for pixel in zero_alpha.chunks_exact_mut(4) {
        pixel[3] = 0;
    }
    renderer.set_textured_indexed_meshes(
        mesh,
        &[Some(OpaqueBaseColor {
            rgba: &zero_alpha,
            ..map
        })],
    )?;
    assert_eq!(
        textured,
        capture(&mut renderer).await?,
        "opaque materials must ignore base-color alpha"
    );

    fs::create_dir_all(output)?;
    write_png(&output.join("lantern-base-color.png"), &textured)?;
    write_png(&output.join("lantern-white.png"), &white)?;
    let report = json!({
        "workload": "Photoreal studio Lantern body, opaque base color",
        "asset": "public/scenes/photoreal-studio/Lantern.glb",
        "adapter": info.name, "backend": format!("{:?}", info.backend),
        "driver": info.driver, "driver_info": info.driver_info,
        "output_size": [WIDTH, HEIGHT], "srgb_texture_size": fixture.size,
        "vertices": fixture.geometry.vertices.len(), "triangles": fixture.geometry.indices.len() / 3,
        "changed_rgb_pixels_vs_white": texture_delta, "changed_rgb_pixels_vs_constant_uv": uv_delta,
        "changed_pixel_min_channel_delta": 3, "white_fallback_exact": true,
        "missing_uv_rejected": true, "opaque_alpha_ignored": true,
    });
    let report = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &report)?;
    println!("{report}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [backend, output] = args.as_slice() else {
        return Err("usage: textured_studio <vulkan|dx12> <output directory>".into());
    };
    let backend = match backend.to_str() {
        Some("vulkan") => wgpu::Backends::VULKAN,
        Some("dx12") => wgpu::Backends::DX12,
        _ => return Err("backend must be vulkan or dx12".into()),
    };
    pollster::block_on(run(backend, Path::new(output)))
}
