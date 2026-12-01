use bevy::{
    asset::{AssetPlugin, RenderAssetUsages},
    camera::{Exposure, PerspectiveProjection, Projection},
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    diagnostic::DiagnosticsStore,
    gltf::GltfAssetLabel,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    light::GlobalAmbientLight,
    prelude::*,
    render::{
        RenderPlugin,
        diagnostic::RenderDiagnosticsPlugin,
        renderer::RenderAdapterInfo,
        settings::{Backends, RenderCreation, WgpuSettings},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::{PresentMode, WindowResolution},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Instant};

const GPU_SUFFIX: &str = "main_opaque_pass_3d/elapsed_gpu";
const CPU_SUFFIX: &str = "main_opaque_pass_3d/elapsed_cpu";

#[derive(Resource)]
struct Bench {
    job: Value,
    output: PathBuf,
    target: Vec3,
    gpu_ms: Vec<f64>,
    render_cpu_ms: Vec<f64>,
    last_gpu: Option<Instant>,
    warmed: usize,
    started: Instant,
    frame: usize,
    view: usize,
    pending: bool,
    view_set: Option<usize>,
    imported: Option<Value>,
}

fn vector(value: &Value) -> Vec3 {
    Vec3::from_array(std::array::from_fn(|i| {
        value[i].as_f64().expect("camera component") as f32
    }))
}

fn main() {
    let job_path = std::env::args_os()
        .nth(1)
        .expect("Invoke with a benchmark job JSON file");
    let job: Value =
        serde_json::from_slice(&fs::read(job_path).expect("read job")).expect("parse job");
    let output = PathBuf::from(job["output"].as_str().expect("output directory"));
    let target = vector(&job["camera"]["target"]);
    let width = job["width"].as_u64().expect("width") as u32;
    let height = job["height"].as_u64().expect("height") as u32;
    let options = DefaultPlugins
        .set(AssetPlugin {
            file_path: job["assets"].as_str().expect("asset root").into(),
            ..default()
        })
        .set(WindowPlugin {
            primary_window: Some(Window {
                title: "Matched Bevy benchmark".into(),
                resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
                present_mode: PresentMode::AutoNoVsync,
                resizable: false,
                ..default()
            }),
            ..default()
        })
        .set(RenderPlugin {
            render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                backends: Some(Backends::VULKAN),
                ..default()
            })),
            ..default()
        });

    App::new()
        .add_plugins(options)
        .add_plugins(RenderDiagnosticsPlugin)
        .insert_resource(ClearColor(Color::BLACK))
        .insert_resource(GlobalAmbientLight::NONE)
        .insert_resource(Bench {
            job,
            output,
            target,
            gpu_ms: Vec::new(),
            render_cpu_ms: Vec::new(),
            last_gpu: None,
            warmed: 0,
            started: Instant::now(),
            frame: 0,
            view: 0,
            pending: false,
            view_set: None,
            imported: None,
        })
        .add_systems(Startup, setup)
        .add_systems(Update, advance)
        .run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>, bench: Res<Bench>) {
    let fixture = bench.job["fixture"].as_str().expect("fixture filename");
    commands.spawn(WorldAssetRoot(
        assets.load(GltfAssetLabel::Scene(0).from_asset(fixture.to_owned())),
    ));
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: (bench.job["camera"]["fov"].as_f64().expect("fov") as f32).to_radians(),
            near: bench.job["camera"]["near"].as_f64().expect("near") as f32,
            far: bench.job["camera"]["far"].as_f64().expect("far") as f32,
            ..default()
        }),
        // Cancel the physical-camera exposure normalization for the shared linear fixture.
        Exposure {
            ev100: -1.2_f32.log2(),
        },
        Tonemapping::None,
        DebandDither::Disabled,
        Msaa::Off,
        Transform::from_translation(vector(&bench.job["views"][0]["eye"]))
            .looking_at(bench.target, Vec3::Y),
    ));
}

fn advance(
    mut commands: Commands,
    mut bench: ResMut<Bench>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
    mut lights: Query<&mut DirectionalLight>,
    visible_meshes: Query<&MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    diagnostics: Res<DiagnosticsStore>,
    adapter: Option<Res<RenderAdapterInfo>>,
    mut exit: MessageWriter<AppExit>,
) {
    if bench.imported.is_none() {
        let mesh_count = visible_meshes.iter().count();
        if mesh_count != 101 {
            return;
        }
        let Ok(mut light) = lights.single_mut() else {
            return;
        };
        for (_, material) in materials.iter_mut() {
            material.reflectance = 0.0;
            material.specular_tint = Color::BLACK;
        }
        let original = light.illuminance;
        light.illuminance = bench.job["light_intensity"]
            .as_f64()
            .expect("light intensity") as f32;
        light.shadow_maps_enabled = false;
        bench.imported = Some(json!({
            "meshes": mesh_count,
            "original_light_illuminance": original,
            "configured_light_illuminance": light.illuminance,
        }));
    }

    if bench.warmed < 60 {
        let primitives = diagnostics
            .iter()
            .find(|metric| {
                metric
                    .path()
                    .as_str()
                    .ends_with("main_opaque_pass_3d/clipper_primitives_out")
            })
            .and_then(|metric| metric.value())
            .unwrap_or(0.0);
        if primitives > 0.0 {
            bench.warmed += 1;
        } else {
            assert!(
                bench.started.elapsed().as_secs() < 15,
                "Bevy opaque pipeline drew no primitives in 15 seconds"
            );
        }
        return;
    }
    let mode = bench.job["mode"].as_str().expect("mode");
    if mode == "quality" {
        if bench.pending {
            return;
        }
        if let Some(sample) = bench.job["views"].get(bench.view) {
            if bench.view_set != Some(bench.view) {
                **camera = Transform::from_translation(vector(&sample["eye"]))
                    .looking_at(bench.target, Vec3::Y);
                bench.view_set = Some(bench.view);
                return;
            }
            let frame = sample["frame"].as_u64().expect("capture frame");
            let output = bench.output.join(format!("bevy-f{frame}"));
            bench.pending = true;
            commands.spawn(Screenshot::primary_window()).observe(
                move |captured: On<ScreenshotCaptured>, mut bench: ResMut<Bench>| {
                    let reference = bench.job["views"][bench.view]["reference"]
                        .as_str()
                        .expect("reference PNG");
                    let image = Image::from_buffer(
                        &fs::read(reference).expect("read reference PNG"),
                        ImageType::Extension("png"),
                        CompressedImageFormats::NONE,
                        true,
                        ImageSampler::Default,
                        RenderAssetUsages::MAIN_WORLD,
                    )
                    .expect("decode reference PNG");
                    let reference = image
                        .try_into_dynamic()
                        .expect("convert reference PNG")
                        .to_rgba8();
                    fs::write(
                        bench.output.join(format!("browser-f{frame}.rgba")),
                        reference.as_raw(),
                    )
                    .expect("save reference RGBA");
                    let pixels = captured
                        .image
                        .clone()
                        .try_into_dynamic()
                        .expect("read screenshot")
                        .to_rgba8();
                    assert_eq!((pixels.width(), pixels.height()), (1280, 720));
                    fs::write(output.with_extension("rgba"), pixels.as_raw()).expect("save RGBA");
                    pixels.save(output.with_extension("png")).expect("save PNG");
                    bench.pending = false;
                    bench.view += 1;
                },
            );
            return;
        }
    } else {
        let positions = bench.job["positions"]
            .as_array()
            .expect("timed camera positions");
        **camera = Transform::from_translation(vector(&positions[bench.frame % positions.len()]))
            .looking_at(bench.target, Vec3::Y);
        bench.frame += 1;
        assert!(
            bench.frame < 6000,
            "render diagnostics did not produce 240 GPU samples"
        );
        if let Some(measurement) = diagnostics
            .iter()
            .find(|metric| metric.path().as_str().ends_with(GPU_SUFFIX))
            .and_then(|metric| metric.measurement())
        {
            if bench.last_gpu != Some(measurement.time) && measurement.value > 0.0 {
                bench.last_gpu = Some(measurement.time);
                bench.gpu_ms.push(measurement.value);
                if let Some(cpu) = diagnostics
                    .iter()
                    .find(|metric| metric.path().as_str().ends_with(CPU_SUFFIX))
                    .and_then(|metric| metric.value())
                {
                    bench.render_cpu_ms.push(cpu);
                }
            }
        }
        if bench.gpu_ms.len() != 240 {
            return;
        }
    }

    let details = adapter.as_ref().map(|info| {
        json!({
            "name": info.name,
            "backend": format!("{:?}", info.backend),
            "driver": info.driver,
            "driver_info": info.driver_info,
        })
    });
    let result = json!({
        "engine": "bevy 0.20.1",
        "adapter": details,
        "imported": bench.imported,
        "gpu_ms": bench.gpu_ms,
        "render_cpu_ms": bench.render_cpu_ms,
        "diagnostic_paths": diagnostics.iter().map(|metric| metric.path().as_str()).collect::<Vec<_>>(),
    });
    fs::write(
        bench.output.join("bevy.json"),
        serde_json::to_vec_pretty(&result).unwrap(),
    )
    .expect("write benchmark receipt");
    exit.write(AppExit::Success);
}
