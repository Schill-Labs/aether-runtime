use aether_render::{
    Camera, Light, MeshInstance, RenderError, SurfaceRenderer, TemporalFrame, TemporalInstance,
};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use std::time::{Duration, Instant};

const SIZE: [u32; 2] = [320, 180];
const READBACK_BYTES: u64 = 3 * 8 * 4;
const READBACK: &str = r#"
struct Sample {
    color: vec4<f32>,
    motion_depth: vec4<f32>,
};
@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var<storage, read_write> samples: array<Sample>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let dims = textureDimensions(depth);
    let points = array<vec2<u32>, 3>(
        dims / 2u,
        vec2<u32>(dims.x / 2u, dims.y * 4u / 5u),
        dims / vec2<u32>(8u, 10u),
    );
    let p = vec2<i32>(points[id.x]);
    samples[id.x].color = textureLoad(hdr, p, 0);
    samples[id.x].motion_depth = vec4<f32>(textureLoad(motion, p, 0).xy, textureLoad(depth, p, 0), 0.0);
}
"#;

#[derive(Clone, Copy, Debug)]
struct Sample {
    color: [f32; 4],
    motion: Vec2,
    depth: f32,
}

pub fn run(
    mut renderer: SurfaceRenderer<'_>,
    output: [u32; 2],
    quit_requested: impl Fn() -> bool,
) -> Result<(), RenderError> {
    let camera = Camera {
        eye: [0.0, 1.25, 5.0],
        target: [0.0, 1.25, 0.0],
        ..Camera::default()
    };
    let cube = TemporalInstance {
        id: 7,
        mesh: MeshInstance::dielectric([0.0, 1.25, 0.0], 1.5, [1.0, 0.2, 0.05], 0.4),
    };
    let landmark = TemporalInstance {
        id: 11,
        mesh: MeshInstance::metal_cube([0.0, 0.0, -0.5], 1.0, [0.4, 0.8, 1.0]),
    };
    renderer.set_light(Light {
        intensity: 22.0,
        ..Light::default()
    });
    renderer.set_temporal_scene(camera, &[cube, landmark])?;
    let first = present_sample(&mut renderer, true, [0.0; 2], &quit_requested)?;
    ensure(first[0].color[0] > 1.0, "HDR highlight was clipped")?;
    ensure(
        first[0].depth < first[1].depth && first[1].depth < 1.0,
        "object and landmark depth are not registered",
    )?;
    ensure(
        first.iter().all(|sample| sample.motion == Vec2::ZERO),
        "first history must be zero",
    )?;

    let jitter = [0.25, -0.35];
    renderer.set_temporal_jitter(jitter)?;
    let still = present_sample(&mut renderer, false, jitter, &quit_requested)?;
    check_motion(still[0], Vec2::ZERO, "stationary object with jitter")?;
    check_motion(still[1], Vec2::ZERO, "stationary landmark with jitter")?;

    let mut moved = cube;
    moved.mesh.position[0] += 0.3;
    moved.mesh.yaw = 0.12;
    renderer.set_temporal_scene(camera, &[landmark, moved])?;
    let object = present_sample(&mut renderer, false, jitter, &quit_requested)?;
    let object_motion = expected_motion(
        object[0],
        [SIZE[0] / 2, SIZE[1] / 2],
        camera,
        camera,
        jitter,
        model(cube.mesh) * model(moved.mesh).inverse(),
    );
    ensure(
        object_motion.x < -3.0 && object[0].color[0] > 1.0,
        "object-motion fixture missed the HDR cube",
    )?;
    check_motion(
        object[0],
        object_motion,
        "translated and rotated object after list reorder",
    )?;
    check_motion(object[1], Vec2::ZERO, "landmark while object moved")?;

    let moved_camera = Camera {
        eye: [0.22, 1.37, 5.0],
        target: [0.22, 1.37, 0.0],
        ..camera
    };
    renderer.set_temporal_scene(moved_camera, &[landmark, moved])?;
    let camera_motion = present_sample(&mut renderer, false, jitter, &quit_requested)?;
    for (sample, point) in [
        (camera_motion[0], [SIZE[0] / 2, SIZE[1] / 2]),
        (camera_motion[1], [SIZE[0] / 2, SIZE[1] * 4 / 5]),
    ] {
        let expected = expected_motion(sample, point, camera, moved_camera, jitter, Mat4::IDENTITY);
        ensure(
            expected.x > 2.0 && expected.y < -1.0,
            "camera fixture missed expected motion",
        )?;
        check_motion(sample, expected, "camera translation")?;
    }
    ensure(
        camera_motion[2].depth == 1.0 && camera_motion[2].motion == Vec2::ZERO,
        "background depth or motion was not cleared",
    )?;

    renderer.set_temporal_scene(camera, &[landmark, TemporalInstance { id: 13, ..moved }])?;
    let spawned = present_sample(&mut renderer, false, jitter, &quit_requested)?;
    check_motion(spawned[0], Vec2::ZERO, "new object with moving camera")?;
    ensure(
        spawned[1].motion.length() > 2.0,
        "new object reset other objects or camera history",
    )?;

    renderer.reset_temporal_history();
    renderer.set_temporal_scene(moved_camera, &[landmark, moved])?;
    let reset = present_sample(&mut renderer, true, jitter, &quit_requested)?;
    ensure(
        reset.iter().all(|sample| sample.motion == Vec2::ZERO),
        "reset kept stale motion",
    )?;

    let adapter = renderer.adapter_info();
    println!(
        "{}",
        serde_json::json!({
            "adapter": adapter.name,
            "backend": format!("{:?}", adapter.backend),
            "surface_format": format!("{:?}", renderer.format()),
            "render_extent": SIZE,
            "output_extent": output,
            "presented_frames": 6,
            "hdr_red": first[0].color[0],
            "object_depth": first[0].depth,
        "landmark_depth": first[1].depth,
            "object_motion_px": object[0].motion.to_array(),
        "camera_landmark_motion_px": camera_motion[1].motion.to_array(),
            "jitter_px": jitter,
            "checks": ["first_frame", "static_jitter", "object_translation_rotation", "object_reorder",
                       "camera", "background", "new_object", "reset"],
        })
    );
    Ok(())
}

fn ensure(condition: bool, context: &str) -> Result<(), RenderError> {
    if condition {
        Ok(())
    } else {
        Err(RenderError::Temporal(context.into()))
    }
}

fn check_motion(sample: Sample, expected: Vec2, context: &str) -> Result<(), RenderError> {
    if (sample.motion - expected).length() > 0.06 || !sample.motion.is_finite() {
        return Err(RenderError::Temporal(format!(
            "{context}: got {:?}, expected {expected:?}",
            sample.motion
        )));
    }
    Ok(())
}

fn model(mesh: MeshInstance) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::splat(mesh.scale),
        Quat::from_rotation_y(mesh.yaw),
        Vec3::from_array(mesh.position),
    )
}

fn expected_motion(
    sample: Sample,
    pixel: [u32; 2],
    previous_camera: Camera,
    current_camera: Camera,
    jitter: [f32; 2],
    previous_world_from_current: Mat4,
) -> Vec2 {
    let size = Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
    let aspect = size.x / size.y;
    let current =
        Vec2::new(pixel[0] as f32 + 0.5, pixel[1] as f32 + 0.5) - Vec2::from_array(jitter);
    let ndc = current / size * Vec2::new(2.0, -2.0) + Vec2::new(-1.0, 1.0);
    let world =
        current_camera.view_proj(aspect).0.inverse() * Vec4::new(ndc.x, ndc.y, sample.depth, 1.0);
    let previous = previous_camera.view_proj(aspect).0 * previous_world_from_current * world;
    let previous_ndc = previous.truncate().truncate() / previous.w;
    let previous_pixel = (previous_ndc * Vec2::new(0.5, -0.5) + Vec2::splat(0.5)) * size;
    previous_pixel - current
}

fn present_sample(
    renderer: &mut SurfaceRenderer<'_>,
    reset: bool,
    jitter: [f32; 2],
    quit_requested: &impl Fn() -> bool,
) -> Result<[Sample; 3], RenderError> {
    let started = Instant::now();
    while !quit_requested() && started.elapsed() < Duration::from_secs(5) {
        let mut samples = None;
        if renderer.present_with(|frame, output| {
            ensure(
                output.texture().width() == SIZE[0] * 2 && output.texture().height() == SIZE[1] * 2,
                "expected full-size swapchain output view",
            )?;
            ensure(
                [frame.width, frame.height] == SIZE
                    && frame.reset == reset
                    && frame.jitter == jitter,
                "invalid temporal frame metadata",
            )?;
            for (texture, format) in [
                (frame.color, wgpu::TextureFormat::Rgba16Float),
                (frame.depth, wgpu::TextureFormat::Depth32Float),
                (frame.motion_vectors, wgpu::TextureFormat::Rg16Float),
            ] {
                ensure(
                    texture.format() == format && [texture.width(), texture.height()] == SIZE,
                    "input texture format or extent mismatch",
                )?;
            }
            samples = Some(read_samples(frame)?);
            Ok(())
        })? {
            return samples.ok_or_else(|| RenderError::Temporal("missing readback".into()));
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    Err(RenderError::Temporal(
        "timed out acquiring a smoke-test frame".into(),
    ))
}

fn read_samples(frame: TemporalFrame<'_>) -> Result<[Sample; 3], RenderError> {
    let device = frame.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("temporal validation"),
        source: wgpu::ShaderSource::Wgsl(READBACK.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("read aligned temporal inputs"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: READBACK_BYTES,
            usage,
            mapped_at_creation: false,
        })
    };
    let values = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let views = [frame.color, frame.depth, frame.motion_vectors]
        .map(|texture| texture.create_view(&Default::default()));
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&views[2]),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: values.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(3, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&values, 0, &staging, 0, READBACK_BYTES);
    frame.queue.submit([encoder.finish()]);

    let slice = staging.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    let error = |message: String| RenderError::MapAsync(message);
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(3)),
        })
        .map_err(|e| error(e.to_string()))?;
    receiver
        .recv_timeout(Duration::from_secs(1))
        .map_err(|e| error(e.to_string()))?
        .map_err(|e| error(e.to_string()))?;
    let bytes = slice.get_mapped_range().map_err(|e| error(e.to_string()))?;
    Ok(std::array::from_fn(|sample| {
        let value = |index| {
            let offset = (sample * 8 + index) * 4;
            f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
        };
        Sample {
            color: std::array::from_fn(value),
            motion: Vec2::new(value(4), value(5)),
            depth: value(6),
        }
    }))
}
