use crate::{Camera, MeshInstance, RenderError, Renderer};

/// Fixed-size surface driven by the same device and queue as the PBR passes.
pub struct SurfaceRenderer<'window> {
    renderer: Renderer,
    surface: wgpu::Surface<'window>,
    config: wgpu::SurfaceConfiguration,
    adapter: wgpu::AdapterInfo,
}

impl<'window> SurfaceRenderer<'window> {
    pub async fn open(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'window>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let (width, height) = (width.max(1), height.max(1));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(RenderError::Surface("adapter cannot present"))?;
        config.format = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(wgpu::TextureFormat::is_srgb)
            .ok_or(RenderError::Surface("no sRGB surface format"))?;
        config.present_mode = wgpu::PresentMode::Fifo;
        let renderer = Renderer::on_adapter(width, height, &adapter, config.format).await?;
        let presentation = Self {
            renderer,
            config,
            surface,
            adapter: adapter.get_info(),
        };
        presentation.configure();
        Ok(presentation)
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn set_scene(&mut self, camera: Camera, instances: &[MeshInstance]) {
        self.renderer.set_camera(camera);
        self.renderer.set_instances(instances);
    }

    /// Returns true after a successful acquire, draw submission and present call.
    pub fn present(&mut self) -> Result<bool, RenderError> {
        use wgpu::CurrentSurfaceTexture as Acquire;
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            Acquire::Success(frame) => (frame, false),
            Acquire::Suboptimal(frame) => (frame, true),
            Acquire::Timeout | Acquire::Occluded => return Ok(false),
            Acquire::Outdated => {
                self.configure();
                return Ok(false);
            }
            Acquire::Lost => return Err(RenderError::Surface("window surface lost")),
            Acquire::Validation => {
                return Err(RenderError::Surface("frame acquire validation failed"))
            }
        };
        let view = frame.texture.create_view(&Default::default());
        self.renderer.upload_and_draw(Some(&view));
        drop(view);
        self.renderer.gpu.as_ref().unwrap().queue.present(frame);
        if reconfigure {
            self.configure();
        }
        Ok(true)
    }

    pub fn wait_idle(&self, timeout: std::time::Duration) -> Result<(), wgpu::PollError> {
        self.renderer
            .gpu
            .as_ref()
            .unwrap()
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(timeout),
            })?;
        Ok(())
    }

    fn configure(&self) {
        self.surface
            .configure(&self.renderer.gpu.as_ref().unwrap().device, &self.config);
    }
}
