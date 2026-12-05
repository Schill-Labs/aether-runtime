use crate::config::{BackendPreference, PresentModePreference, StudioConfig};
use crate::os_integration::{enumerate_monitors, DropQueue, MonitorInfo};
use crate::ui::Rect;
use crate::ui_renderer::{UiDrawList, UiRenderer};
use crate::win32_shell::Win32Window;
use aether_render::{
    preferred_instance_descriptor, AtmosphereConfig, Camera, GraphicsPreset, Renderer,
    SurfaceRenderer, ToneMap,
};

/// The editor's default image: filmic tone mapping instead of the renderer's Reinhard default
/// (`aether-render/src/lib.rs:685`), which compresses mid-tones into a flat, washed-out look.
pub fn apply_editor_look(renderer: &mut Renderer) {
    renderer.set_tone_map(ToneMap::AcesFilmic);
    let _ = renderer.set_exposure(0.4);
}
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Interactive 3D editor viewport camera supporting orbit, pan, WASD fly, and bounds focus (`F`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportCamera {
    pub target: [f32; 3],
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub distance: f32,
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
    /// Fly speed in metres per second (a preference).
    #[serde(default = "default_fly_speed")]
    pub fly_speed: f32,
}

fn default_fly_speed() -> f32 {
    6.0
}

impl Default for ViewportCamera {
    fn default() -> Self {
        Self {
            target: [0.0, 0.5, 0.0],
            yaw_rad: 0.75,
            pitch_rad: 0.34,
            distance: 15.0,
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 500.0,
            fly_speed: default_fly_speed(),
        }
    }
}

impl ViewportCamera {
    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch_rad.cos();
        let offset = Vec3::new(
            self.distance * cp * self.yaw_rad.sin(),
            self.distance * self.pitch_rad.sin(),
            self.distance * cp * self.yaw_rad.cos(),
        );
        Vec3::from_array(self.target) + offset
    }

    pub fn to_render_camera(&self) -> Camera {
        Camera {
            eye: self.eye().to_array(),
            target: self.target,
            up: [0.0, 1.0, 0.0],
            fovy_deg: self.fovy_deg,
            znear: self.znear,
            zfar: self.zfar,
        }
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw_rad -= dx * 0.008;
        self.pitch_rad = (self.pitch_rad + dy * 0.008).clamp(-1.45, 1.45);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let eye = self.eye();
        let target = Vec3::from_array(self.target);
        let fwd = (target - eye).normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();
        let scale = self.distance * 0.002;
        let next = target - right * (dx * scale) + up * (dy * scale);
        self.target = next.to_array();
    }

    pub fn zoom(&mut self, wheel_delta: f32) {
        let factor = (1.0 - wheel_delta * 0.12).clamp(0.5, 1.8);
        self.distance = (self.distance * factor).clamp(0.5, 250.0);
    }

    pub fn fly_step(&mut self, dt_sec: f32, fwd_in: f32, right_in: f32, up_in: f32, sprint: bool) {
        let speed = if sprint { self.fly_speed * 2.7 } else { self.fly_speed } * dt_sec;
        let eye = self.eye();
        let target = Vec3::from_array(self.target);
        let fwd = (target - eye).normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let delta = fwd * (fwd_in * speed) + right * (right_in * speed) + Vec3::Y * (up_in * speed);
        self.target = (target + delta).to_array();
    }

    /// Aim the camera: look from `eye` at `target`.
    pub fn set_eye_target(&mut self, eye: [f32; 3], target: [f32; 3]) {
        let offset = Vec3::from_array(eye) - Vec3::from_array(target);
        let distance = offset.length();
        if !distance.is_finite() || distance < 1e-4 {
            return;
        }
        self.target = target;
        self.distance = distance.clamp(0.05, 500.0);
        self.pitch_rad = (offset.y / distance).clamp(-1.0, 1.0).asin().clamp(-1.45, 1.45);
        self.yaw_rad = offset.x.atan2(offset.z);
    }

    pub fn focus_on_point(&mut self, center: [f32; 3], radius: f32) {
        self.target = center;
        self.distance = (radius.max(0.5) * 3.2).clamp(1.5, 120.0);
    }
}

/// Map window pixel `(mx, my)` into viewport-local `[0..vp.w, 0..vp.h]` if inside `viewport_rect`.
pub fn window_to_viewport_local(mx: f32, my: f32, viewport_rect: Rect) -> Option<[f32; 2]> {
    if !viewport_rect.contains(mx, my) {
        return None;
    }
    Some([mx - viewport_rect.x, my - viewport_rect.y])
}

/// Map window pixel `(mx, my)` inside `viewport_rect` to output framebuffer pixel `(x, y)` for
/// `Renderer::pick_object_id(x, y)` and `gizmo::camera_ray_from_pixel`.
pub fn window_to_output_pixel(
    mx: f32,
    my: f32,
    viewport_rect: Rect,
    screen_size: (u32, u32),
    output_size: (u32, u32),
) -> Option<[u32; 2]> {
    if !viewport_rect.contains(mx, my) || output_size.0 == 0 || output_size.1 == 0 {
        return None;
    }
    let sx = output_size.0 as f32 / screen_size.0.max(1) as f32;
    let sy = output_size.1 as f32 / screen_size.1.max(1) as f32;
    let ox = (mx * sx).floor().clamp(0.0, (output_size.0 - 1) as f32) as u32;
    let oy = (my * sy).floor().clamp(0.0, (output_size.1 - 1) as f32) as u32;
    Some([ox, oy])
}

/// Negotiate the optimal `wgpu::PresentMode` against adapter/surface capabilities for 120-240 Hz 4K targets.
pub fn negotiate_present_mode(
    supported: &[wgpu::PresentMode],
    pref: PresentModePreference,
) -> wgpu::PresentMode {
    aether_render::negotiate_present_mode(supported, pref.into())
}

/// Structured swapchain negotiation report for telemetry and tests.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SwapchainNegotiationReport {
    pub backend: String,
    pub adapter_name: String,
    pub target_extent: [u32; 2],
    pub target_refresh_hz: u32,
    pub requested_present_mode: PresentModePreference,
    pub negotiated_present_mode: String,
    pub supported_present_modes: Vec<String>,
    pub primary_surface_present_mode: String,
    pub format: String,
}

/// Type of secondary multi-monitor tear-off window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TearOffKind {
    SecondaryViewport,
    OutlinerDock,
    InspectorDock,
    DiagnosticView,
}

impl TearOffKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::SecondaryViewport => "Aether Studio - Tear-Off Viewport",
            Self::OutlinerDock => "Aether Studio - Scene Outliner (Torn Off)",
            Self::InspectorDock => "Aether Studio - Inspector (Torn Off)",
            Self::DiagnosticView => "Aether Studio - Diagnostic View",
        }
    }
}

/// Secondary native Win32 HWND + `wgpu::Surface` sharing the primary `wgpu::Device`/`Queue`.
pub struct TearOffViewport {
    pub id: u64,
    pub kind: TearOffKind,
    pub monitor_index: usize,
    pub window: Win32Window,
    pub surface: Option<wgpu::Surface<'static>>,
    pub config: wgpu::SurfaceConfiguration,
    pub present_mode_pref: PresentModePreference,
    pub negotiated_present_mode: wgpu::PresentMode,
    pub rendered_frames: u64,
    pub close_requested: bool,
}

impl TearOffViewport {
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width == w && self.config.height == h {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        if let Some(surface) = &self.surface {
            surface.configure(device, &self.config);
        }
    }

    pub fn render_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ui_renderer: Option<&mut UiRenderer>,
        draw_list: Option<&UiDrawList>,
    ) -> Result<bool, String> {
        let (events, _) = self.window.pump_events();
        for ev in events {
            match ev {
                crate::win32_shell::WindowEvent::Resized { width, height } => {
                    if width > 0 && height > 0 {
                        self.resize(device, width, height);
                    }
                }
                crate::win32_shell::WindowEvent::CloseRequested => {
                    self.close_requested = true;
                    return Ok(false);
                }
                _ => {}
            }
        }

        let Some(surface) = &self.surface else {
            return Ok(false);
        };
        use wgpu::CurrentSurfaceTexture as Acquire;
        let (frame, reconfigure) = match surface.get_current_texture() {
            Acquire::Success(frame) => (frame, false),
            Acquire::Suboptimal(frame) => (frame, true),
            Acquire::Timeout | Acquire::Occluded => return Ok(false),
            Acquire::Outdated => {
                surface.configure(device, &self.config);
                return Ok(false);
            }
            Acquire::Lost => return Err("tear-off swapchain surface lost".to_string()),
            Acquire::Validation => return Err("tear-off swapchain validation error".to_string()),
        };

        let view = frame.texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-tearoff-clear"),
        });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-tearoff-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.06,
                            g: 0.08,
                            b: 0.11,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
        }
        queue.submit([encoder.finish()]);

        if let (Some(ui), Some(list)) = (ui_renderer, draw_list) {
            ui.render(
                device,
                queue,
                &view,
                self.config.format,
                (self.config.width, self.config.height),
                list,
            );
        }

        drop(view);
        queue.present(frame);
        self.rendered_frames += 1;

        if reconfigure {
            surface.configure(device, &self.config);
        }
        Ok(true)
    }

    /// CRITICAL TEARDOWN ORDER: Wait idle, drop `wgpu::Surface`, then destroy HWND.
    pub fn teardown(&mut self, device: Option<&wgpu::Device>) {
        if let Some(dev) = device {
            let _ = dev.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_millis(500)),
            });
        }
        drop(self.surface.take());
        if let Some(dev) = device {
            let _ = dev.poll(wgpu::PollType::Poll);
        }
        self.window.destroy_now();
    }
}

/// Manages primary DX12/Vulkan `SurfaceRenderer`, offscreen fallback `Renderer`, `UiRenderer`,
/// and multi-monitor tear-off `TearOffViewport` windows.
pub struct ViewportManager {
    pub instance: wgpu::Instance,
    pub backends: wgpu::Backends,
    pub primary_window: Option<Win32Window>,
    pub surface_renderer: Option<SurfaceRenderer<'static>>,
    pub offscreen_renderer: Option<Renderer>,
    pub ui_renderer: Option<UiRenderer>,
    pub tear_offs: Vec<TearOffViewport>,
    pub negotiation: Option<SwapchainNegotiationReport>,
    pub primary_present_mode_pref: PresentModePreference,
    pub graphics_preset: GraphicsPreset,
    pub atmosphere_enabled: bool,
    /// The renderer is set up exactly as the player sets up its own, and the viewport shows the
    /// shipped image. Applying a preset leaves this mode.
    pub shipped_look: bool,
    pub camera: ViewportCamera,
    pub current_size: (u32, u32),
    next_tear_off_id: u64,
}

impl ViewportManager {
    pub fn new(backend_pref: BackendPreference) -> Self {
        let backends = backend_pref.to_wgpu_backends();
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        aether_render::startup::mark("instance_created");
        Self {
            instance,
            backends,
            primary_window: None,
            surface_renderer: None,
            offscreen_renderer: None,
            ui_renderer: None,
            tear_offs: Vec::new(),
            negotiation: None,
            primary_present_mode_pref: PresentModePreference::Auto,
            graphics_preset: GraphicsPreset::UltraCinema,
            shipped_look: true,
            atmosphere_enabled: true,
            camera: ViewportCamera::default(),
            current_size: (1920, 1080),
            next_tear_off_id: 1,
        }
    }

    pub fn apply_graphics_preset(&mut self, preset: GraphicsPreset, atmosphere: bool) {
        self.shipped_look = false;
        self.graphics_preset = preset;
        self.atmosphere_enabled = atmosphere;
        if let Some(sr) = &mut self.surface_renderer {
            sr.set_atmosphere_config(AtmosphereConfig {
                enabled: atmosphere,
                ..Default::default()
            });
            sr.apply_graphics_preset(preset);
        } else if let Some(off) = &mut self.offscreen_renderer {
            off.set_atmosphere_config(AtmosphereConfig {
                enabled: atmosphere,
                ..Default::default()
            });
            off.apply_graphics_preset(preset);
        }
    }

    /// Initialize primary Win32 window + DX12/Vulkan `SurfaceRenderer::open_pbr_taa_with_present_mode` + `UiRenderer`.
    pub fn open_primary_window(
        &mut self,
        cfg: &StudioConfig,
        visible: bool,
        drop_queue: Option<DropQueue>,
    ) -> Result<&SwapchainNegotiationReport, String> {
        let window = Win32Window::open(
            cfg.width,
            cfg.height,
            &cfg.title,
            visible,
            None,
            drop_queue,
        )?;
        aether_render::startup::mark("window_created");
        let client_size = window.client_size();
        let w = client_size.0.max(1);
        let h = client_size.1.max(1);

        self.primary_present_mode_pref = cfg.present_mode;
        let preset: GraphicsPreset = cfg.graphics_preset.into();
        self.shipped_look = !cfg.preview_preset;
        let rt_shadows = !self.shipped_look
            && (cfg.ray_traced_shadows || cfg.graphics_preset.requires_rt());
        let surface = window.create_surface(&self.instance)?;
        let mut sr = pollster::block_on(SurfaceRenderer::open_pbr_taa_with_present_mode(
            &self.instance,
            surface,
            w,
            h,
            rt_shadows,
            cfg.present_mode.into(),
        ))
        .map_err(|e| format!("SurfaceRenderer::open_pbr_taa_with_present_mode failed: {e}"))?;

        apply_editor_look(sr.renderer_mut());
        let atmo_on = !self.shipped_look && !matches!(preset, GraphicsPreset::Performance);
        if !self.shipped_look {
            sr.set_atmosphere_config(AtmosphereConfig {
                enabled: atmo_on,
                ..Default::default()
            });
            sr.apply_graphics_preset(preset);
        }
        self.graphics_preset = preset;
        self.atmosphere_enabled = atmo_on;

        let negotiated = sr.present_mode();
        let supported_modes: Vec<String> = sr
            .supported_present_modes()
            .iter()
            .map(|m| format!("{m:?}"))
            .collect();
        let (dev, queue) = sr.device_queue();
        let ui_renderer = UiRenderer::new(dev, queue, sr.format());
        let adapter_info = sr.adapter_info().clone();

        self.negotiation = Some(SwapchainNegotiationReport {
            backend: format!("{:?}", adapter_info.backend),
            adapter_name: adapter_info.name,
            target_extent: [w, h],
            target_refresh_hz: cfg.fps_cap,
            requested_present_mode: cfg.present_mode,
            negotiated_present_mode: format!("{negotiated:?}"),
            supported_present_modes: supported_modes,
            primary_surface_present_mode: format!("{negotiated:?}"),
            format: format!("{:?}", sr.format()),
        });

        self.primary_window = Some(window);
        self.surface_renderer = Some(sr);
        self.ui_renderer = Some(ui_renderer);
        self.current_size = (w, h);
        Ok(self.negotiation.as_ref().unwrap())
    }

    pub fn look_label(&self) -> &'static str {
        if self.shipped_look {
            "Game view"
        } else {
            self.graphics_preset.as_str()
        }
    }

    /// Leave a preview preset. The renderer is reopened, because a preset leaves state behind.
    pub fn return_to_shipped(&mut self, cfg: &StudioConfig) -> Result<(), String> {
        self.shipped_look = true;
        self.atmosphere_enabled = false;
        if self.primary_window.is_some() {
            let (width, height) = self.current_size;
            self.current_size = (0, 0);
            self.resize_primary(width, height, false)?;
        } else if self.offscreen_renderer.is_some() {
            let mut shipped = cfg.clone();
            shipped.preview_preset = false;
            (shipped.width, shipped.height) = self.current_size;
            self.open_offscreen(&shipped)?;
        }
        Ok(())
    }

    /// Initialize an offscreen hardware GPU `Renderer` (with stub fallback if no GPU adapter).
    pub fn open_offscreen(&mut self, cfg: &StudioConfig) -> Result<(), String> {
        let adapter_opt = pollster::block_on(self.instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .ok();
        aether_render::startup::mark("adapter_ready");

        self.shipped_look = !cfg.preview_preset;
        let rt_shadows = !self.shipped_look && cfg.ray_traced_shadows;
        let mut renderer = if let Some(adapter) = adapter_opt {
            match pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
                cfg.width,
                cfg.height,
                &adapter,
                rt_shadows,
            )) {
                Ok(r) => r,
                Err(_) => pollster::block_on(Renderer::open_offscreen_on_adapter(
                    cfg.width,
                    cfg.height,
                    &adapter,
                    rt_shadows,
                ))
                .unwrap_or_else(|_| Renderer::stub(cfg.width, cfg.height)),
            }
        } else {
            Renderer::stub(cfg.width, cfg.height)
        };

        let preset: GraphicsPreset = cfg.graphics_preset.into();
        self.graphics_preset = preset;
        if !self.shipped_look && (cfg.capture_png.is_some() || cfg.ray_traced_shadows) {
            let atmo_on = !matches!(preset, GraphicsPreset::Performance);
            renderer.set_atmosphere_config(AtmosphereConfig {
                enabled: atmo_on,
                ..Default::default()
            });
            renderer.apply_graphics_preset(preset);
            self.atmosphere_enabled = atmo_on;
        } else {
            self.atmosphere_enabled = false;
        }

        if let Some((dev, queue)) = renderer.device_queue() {
            self.ui_renderer = Some(UiRenderer::new(dev, queue, wgpu::TextureFormat::Rgba8UnormSrgb));
        }
        apply_editor_look(&mut renderer);
        self.offscreen_renderer = Some(renderer);
        self.current_size = (cfg.width, cfg.height);
        Ok(())
    }

    /// CRITICAL RESIZE RULE: Never call `Renderer::resize` on a live GPU `Renderer`.
    /// Wait idle, drop tear-off surfaces and `SurfaceRenderer`, reopen `SurfaceRenderer::open_pbr_taa`,
    /// recreate `UiRenderer`, and recreate/reconfigure all open tear-off surfaces on the new device.
    pub fn resize_primary(
        &mut self,
        width: u32,
        height: u32,
        ray_traced_shadows: bool,
    ) -> Result<bool, String> {
        if width == 0 || height == 0 || (width, height) == self.current_size {
            return Ok(false);
        }
        if self.primary_window.is_none() {
            return Ok(false);
        }
        if let Some(sr) = self.surface_renderer.take() {
            let _ = sr.wait_idle(Duration::from_millis(500));
            for tear in &mut self.tear_offs {
                drop(tear.surface.take());
            }
            drop(sr);
        }
        self.ui_renderer = None;

        let next_surface = self
            .primary_window
            .as_ref()
            .expect("primary_window checked above")
            .create_surface(&self.instance)?;
        let mut sr = pollster::block_on(SurfaceRenderer::open_pbr_taa_with_present_mode(
            &self.instance,
            next_surface,
            width,
            height,
            ray_traced_shadows,
            self.primary_present_mode_pref.into(),
        ))
        .map_err(|e| format!("SurfaceRenderer resize reopen failed: {e}"))?;
        apply_editor_look(sr.renderer_mut());
        if !self.shipped_look {
            sr.set_atmosphere_config(AtmosphereConfig {
                enabled: self.atmosphere_enabled,
                ..Default::default()
            });
            sr.apply_graphics_preset(self.graphics_preset);
        }
        let negotiated = sr.present_mode();
        let supported_modes: Vec<String> = sr
            .supported_present_modes()
            .iter()
            .map(|m| format!("{m:?}"))
            .collect();
        let (dev, queue) = sr.device_queue();
        let ui_renderer = UiRenderer::new(dev, queue, sr.format());
        if let Some(neg) = &mut self.negotiation {
            neg.target_extent = [width, height];
            neg.negotiated_present_mode = format!("{negotiated:?}");
            neg.primary_surface_present_mode = format!("{negotiated:?}");
            neg.supported_present_modes = supported_modes;
        }
        self.surface_renderer = Some(sr);
        self.ui_renderer = Some(ui_renderer);
        self.current_size = (width, height);

        let new_dev = self
            .surface_renderer
            .as_ref()
            .expect("surface_renderer just set")
            .device_queue()
            .0;
        for tear in &mut self.tear_offs {
            let surface = tear.window.create_surface(&self.instance)?;
            let adapter = pollster::block_on(self.instance.request_adapter(
                &wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                },
            ))
            .map_err(|_| "no compatible adapter for tear-off surface after resize".to_string())?;
            let caps = surface.get_capabilities(&adapter);
            let negotiated = negotiate_present_mode(&caps.present_modes, tear.present_mode_pref);
            let cw = tear.config.width.max(1);
            let ch = tear.config.height.max(1);
            let mut config = surface
                .get_default_config(&adapter, cw, ch)
                .ok_or_else(|| {
                    "tear-off surface unsupported by adapter after resize".to_string()
                })?;
            if let Some(srgb_fmt) = caps.formats.iter().copied().find(wgpu::TextureFormat::is_srgb) {
                config.format = srgb_fmt;
            }
            config.present_mode = negotiated;
            surface.configure(new_dev, &config);
            tear.config = config;
            tear.negotiated_present_mode = negotiated;
            tear.surface = Some(surface);
        }

        Ok(true)
    }

    /// Spawn a secondary native Win32 tear-off viewport on `monitor_index` sharing primary `device_queue()`.
    pub fn spawn_tear_off(
        &mut self,
        kind: TearOffKind,
        monitor_index: usize,
        width: u32,
        height: u32,
        present_mode_pref: PresentModePreference,
        visible: bool,
    ) -> Result<u64, String> {
        if self.active_device().is_none() {
            return Err(
                "cannot spawn tear-off viewport without an active primary or offscreen GPU device"
                    .to_string(),
            );
        }
        let monitors: Vec<MonitorInfo> = enumerate_monitors();
        let monitor = monitors
            .get(monitor_index)
            .or_else(|| monitors.first())
            .cloned()
            .unwrap_or(MonitorInfo {
                index: 0,
                device_name: "DISPLAY0".to_string(),
                bounds: [0, 0, 1920, 1080],
                work_area: [0, 0, 1920, 1040],
                is_primary: true,
                dpi_scale: 1.0,
            });
        let origin = [monitor.work_area[0] + 40, monitor.work_area[1] + 40];
        let win = Win32Window::open(
            width.max(160),
            height.max(120),
            kind.title(),
            visible,
            Some(origin),
            None,
        )?;
        let client = win.client_size();
        let cw = client.0.max(1);
        let ch = client.1.max(1);

        let surface = win.create_surface(&self.instance)?;
        let adapter = pollster::block_on(self.instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .map_err(|_| "no compatible adapter for tear-off surface".to_string())?;

        let caps = surface.get_capabilities(&adapter);
        let negotiated = negotiate_present_mode(&caps.present_modes, present_mode_pref);
        let mut config = surface
            .get_default_config(&adapter, cw, ch)
            .ok_or_else(|| "tear-off surface unsupported by adapter".to_string())?;
        if let Some(srgb_fmt) = caps.formats.iter().copied().find(wgpu::TextureFormat::is_srgb) {
            config.format = srgb_fmt;
        }
        config.present_mode = negotiated;

        if let Some(sr) = &self.surface_renderer {
            let (dev, _) = sr.device_queue();
            surface.configure(dev, &config);
        } else if let Some(off) = &self.offscreen_renderer {
            if let Some((dev, _)) = off.device_queue() {
                surface.configure(dev, &config);
            }
        }

        let id = self.next_tear_off_id;
        self.next_tear_off_id += 1;
        self.tear_offs.push(TearOffViewport {
            id,
            kind,
            monitor_index: monitor.index,
            window: win,
            surface: Some(surface),
            config,
            present_mode_pref,
            negotiated_present_mode: negotiated,
            rendered_frames: 0,
            close_requested: false,
        });
        Ok(id)
    }

    pub fn active_device(&self) -> Option<&wgpu::Device> {
        if let Some(sr) = &self.surface_renderer {
            Some(sr.device_queue().0)
        } else if let Some(off) = &self.offscreen_renderer {
            off.device_queue().map(|(d, _)| d)
        } else {
            None
        }
    }

    pub fn active_renderer_mut(&mut self) -> Option<&mut Renderer> {
        if let Some(sr) = &mut self.surface_renderer {
            Some(sr.renderer_mut())
        } else {
            self.offscreen_renderer.as_mut()
        }
    }

    pub fn close_tear_off(&mut self, id: u64) -> bool {
        let Some(pos) = self.tear_offs.iter().position(|t| t.id == id) else {
            return false;
        };
        let mut tear = self.tear_offs.remove(pos);
        let dev_ref = self.active_device();
        tear.teardown(dev_ref);
        true
    }

    pub fn close_all_tear_offs(&mut self) {
        let mut drained = std::mem::take(&mut self.tear_offs);
        let dev_ref = self.active_device();
        for tear in &mut drained {
            tear.teardown(dev_ref);
        }
    }
}

impl Drop for ViewportManager {
    fn drop(&mut self) {
        self.close_all_tear_offs();
        if let Some(sr) = self.surface_renderer.take() {
            let _ = sr.wait_idle(Duration::from_millis(500));
            drop(sr);
        }
        self.ui_renderer = None;
        self.offscreen_renderer = None;
        if let Some(mut win) = self.primary_window.take() {
            win.destroy_now();
        }
    }
}
