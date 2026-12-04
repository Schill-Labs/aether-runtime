use super::display::Display;
use super::game::Scene;
use super::win::{quit_requested, require_dx12, Window};
use aether_render::{amd_framegen::AmdFrameGeneration, RenderError, Renderer, SurfaceRenderer};
use serde_json::{json, Value};
use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};
use wgpu::{Device, Instance, Queue, Surface};

pub(super) struct Settings<'a> {
    pub extent: [u32; 2],
    pub loader: &'a Path,
    pub frames: Option<u32>,
    pub orb_rush: bool,
    pub capture: Option<&'a Path>,
}

fn setup(
    device: &Device,
    queue: &Queue,
    loader: &Path,
    extent: [u32; 2],
) -> Result<([u32; 2], AmdFrameGeneration), RenderError> {
    let fg = AmdFrameGeneration::open(device, queue, loader, extent).map_err(temporal_error)?;
    Ok((extent, fg))
}

fn temporal_error(error: Box<dyn Error>) -> RenderError {
    RenderError::Temporal(error.to_string())
}

pub(super) fn headless(instance: &Instance, options: Settings<'_>) -> Result<(), Box<dyn Error>> {
    let frames = options.frames.ok_or("missing frame count")?;
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    let (mut renderer, mut fg) =
        pollster::block_on(Renderer::open_temporal_with(&adapter, |device, queue| {
            setup(device, queue, options.loader, options.extent)
        }))?;
    let mut scene = Scene::load(options.orb_rush)?;
    if let Some(geometry) = scene.geometry() {
        renderer.set_indexed_meshes(&geometry.meshes)?;
        renderer.set_clear(geometry.clear);
        renderer.set_light(geometry.light);
    }
    let mut audit = Audit::default();
    let started = Instant::now();
    for index in 0..frames {
        scene.update(index, true, u8::from(options.orb_rush), 1.0 / 60.0)?;
        renderer.set_temporal_scene(scene.camera(), scene.instances())?;
        renderer.render_temporal(|frame| {
            let (source, reset) = (frame.color, frame.reset);
            // This render owns the inputs and matches the generator device and queue.
            unsafe {
                fg.dispatch(frame, 1000.0 / 60.0).map_err(temporal_error)?;
            }
            // Observe consecutive pairs at the start and end without reading back every frame.
            if index < 6 || index >= frames.saturating_sub(2) {
                audit
                    .sample(&fg, index, source, reset)
                    .map_err(temporal_error)?;
            }
            Ok(())
        })?;
    }
    if let Some(dir) = options.capture {
        audit
            .witness
            .as_ref()
            .ok_or("no distinct generated frame was observed")?
            .write(dir)?;
    }
    println!(
        "{}",
        json!({
            "headless": true,
            "scene": scene.name(),
            "geometry": scene.geometry_receipt(),
            "goal": scene.goal(),
            "backend": format!("{:?}", info.backend),
            "adapter": info.name,
            "driver": info.driver,
            "extent": options.extent,
            "frame_generation": provider(&fg),
            "rendered_frames": frames,
            "elapsed_wall_ms": started.elapsed().as_secs_f64() * 1000.0,
            "examined_pairs": audit.examined_pairs,
            "distinct_generated_pairs": audit.distinct_pairs,
            "witness": audit.witness.as_ref().map(Witness::receipt),
        })
    );
    Ok(())
}

pub(super) fn windowed(
    instance: &Instance,
    surface: Surface<'_>,
    window: &Window,
    options: Settings<'_>,
) -> Result<(), Box<dyn Error>> {
    let (mut renderer, mut fg) = pollster::block_on(SurfaceRenderer::open_temporal_with(
        instance,
        surface,
        options.extent,
        |device, queue, output| setup(device, queue, options.loader, output),
    ))?;
    require_dx12(&renderer)?;
    let mut scene = Scene::load(options.orb_rush)?;
    if let Some(geometry) = scene.geometry() {
        renderer.set_indexed_meshes(&geometry.meshes)?;
        renderer.set_clear(geometry.clear);
        renderer.set_light(geometry.light);
    }
    let format = renderer.format();
    let generated = Display::new(renderer.device_queue().0, format, fg.output());
    let mut real: Option<Display> = None;
    let mut real_presents = 0u64;
    let mut generated_presents = 0u64;
    let mut pending_real = false;
    let mut step = None;
    let mut goal_announced = false;

    window.show();
    let started = Instant::now();
    let mut last_frame = started;
    while !quit_requested() && options.frames.is_none_or(|n| real_presents < u64::from(n)) {
        if options.frames.is_some() && started.elapsed() > Duration::from_secs(10) {
            return Err(format!(
                "timed out after {real_presents} real and {generated_presents} generated presents"
            )
            .into());
        }

        if pending_real {
            let drawn = renderer.present_last_composited(|frame, view| {
                real.as_ref()
                    .ok_or(RenderError::Surface("missing real-frame display"))?
                    .draw(frame.device, frame.queue, view);
                Ok(())
            })?;
            if drawn {
                real_presents += 1;
                pending_real = false;
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
            continue;
        }

        let seconds = if let Some(seconds) = step {
            seconds
        } else {
            let now = Instant::now();
            let seconds = if real_presents == 0 {
                1.0 / 60.0
            } else {
                now.duration_since(last_frame)
                    .as_secs_f64()
                    .clamp(0.001, 0.1)
            };
            last_frame = now;
            scene.update(real_presents as u32, true, window.movement(), seconds)?;
            if !goal_announced && scene.goal().is_some_and(|goal| goal["won"] == true) {
                window.announce_goal()?;
                goal_announced = true;
            }
            renderer.set_temporal_scene(scene.camera(), scene.instances())?;
            step = Some(seconds);
            seconds
        };
        let mut interpolated = false;
        let drawn = renderer.present_composited(|frame, view| {
            let (device, queue) = (frame.device, frame.queue);
            let real = real.get_or_insert_with(|| Display::new(device, format, frame.color));
            interpolated = !frame.reset;
            // Both color destinations use the same device and queue as this render.
            unsafe {
                fg.dispatch(frame, (seconds * 1000.0) as f32)
                    .map_err(temporal_error)?;
            }
            let display = if interpolated { &generated } else { real };
            display.draw(device, queue, view);
            Ok(())
        })?;
        if !drawn {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }
        step = None;
        if interpolated {
            generated_presents += 1;
            pending_real = true;
        } else {
            real_presents += 1;
        }
    }
    renderer.wait_idle(Duration::from_secs(3))?;
    if options
        .frames
        .is_some_and(|n| real_presents != u64::from(n))
    {
        return Err(format!("window closed after {real_presents} real presents").into());
    }
    let adapter = renderer.adapter_info();
    println!(
        "{}",
        json!({
            "headless": false,
            "scene": scene.name(),
            "geometry": scene.geometry_receipt(),
            "goal": scene.goal(),
            "backend": format!("{:?}", adapter.backend),
            "adapter": adapter.name,
            "driver": adapter.driver,
            "extent": options.extent,
            "format": format!("{format:?}"),
            "present_mode": format!("{:?}", renderer.present_mode()),
            "frame_generation": provider(&fg),
            "real_present_calls": real_presents,
            "generated_present_calls": generated_presents,
            "present_calls": real_presents + generated_presents,
            "elapsed_wall_ms": started.elapsed().as_secs_f64() * 1000.0,
        })
    );
    Ok(())
}

fn provider(fg: &AmdFrameGeneration) -> Value {
    let (version, id) = fg.provider();
    json!({ "name": "AMD FSR Frame Generation", "version": version,
            "id": format!("{id:016x}"), "method": "manual_dx12" })
}

#[derive(Default)]
struct Audit {
    previous: Option<(u32, Vec<u8>)>,
    witness: Option<Witness>,
    examined_pairs: u32,
    distinct_pairs: u32,
}

impl Audit {
    fn sample(
        &mut self,
        fg: &AmdFrameGeneration,
        index: u32,
        source: &wgpu::Texture,
        reset: bool,
    ) -> Result<(), Box<dyn Error>> {
        let current = fg.capture_rgba16(source)?;
        if let Some((before, previous)) = self.previous.take() {
            if before + 1 == index && !reset {
                self.examined_pairs += 1;
                let endpoint_differences = differing_pixels(&previous, &current);
                if endpoint_differences > 0 {
                    let generated = fg.capture_rgba16(fg.output())?;
                    let differences = [
                        endpoint_differences,
                        differing_pixels(&previous, &generated),
                        differing_pixels(&generated, &current),
                    ];
                    if differences.into_iter().all(|count| count > 0) {
                        self.distinct_pairs += 1;
                        if self.witness.is_none() {
                            self.witness = Some(Witness {
                                frame_ids: [before, index],
                                differences,
                                previous,
                                generated,
                                current: current.clone(),
                            });
                        }
                    }
                }
            }
        }
        self.previous = Some((index, current));
        Ok(())
    }
}

struct Witness {
    frame_ids: [u32; 2],
    differences: [usize; 3],
    previous: Vec<u8>,
    generated: Vec<u8>,
    current: Vec<u8>,
}

impl Witness {
    fn write(&self, dir: &Path) -> Result<(), Box<dyn Error>> {
        std::fs::create_dir_all(dir)?;
        for (name, bytes) in [
            ("previous.rgba16f", &self.previous),
            ("generated.rgba16f", &self.generated),
            ("current.rgba16f", &self.current),
        ] {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(name))?
                .write_all(bytes)?;
        }
        Ok(())
    }

    fn receipt(&self) -> Value {
        json!({ "frame_ids": self.frame_ids, "bytes_per_frame": self.generated.len(),
                "previous_current_rgb_pixels": self.differences[0],
                "previous_generated_rgb_pixels": self.differences[1],
                "generated_current_rgb_pixels": self.differences[2] })
    }
}

fn differing_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(8)
        .zip(b.chunks_exact(8))
        .filter(|(a, b)| a[..6] != b[..6])
        .count()
}
