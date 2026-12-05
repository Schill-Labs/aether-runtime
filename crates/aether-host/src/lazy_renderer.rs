//! A host-session renderer that is only created when something first uses it.
//!
//! The editor draws through its own viewport renderer, so the host session's offscreen renderer
//! (a second device, a second set of pipelines) is not needed to reach the first frame. It is
//! opened the first time the session touches it, from a captured adapter and the same settings the
//! eager path would have used.
use aether_render::{Renderer, VTexBudgetConfig};
use std::cell::OnceCell;
use std::ops::{Deref, DerefMut};

/// What the eager path would have passed to the renderer constructor.
pub(crate) struct LazyParams {
    pub width: u32,
    pub height: u32,
    pub adapter: Option<wgpu::Adapter>,
    pub ray_traced_shadows: bool,
    pub taa: bool,
}

pub(crate) fn open_host_renderer(p: &LazyParams) -> Result<Box<Renderer>, String> {
    let Some(adapter) = p.adapter.as_ref() else {
        return Ok(Box::new(Renderer::stub(p.width, p.height)));
    };
    let mut renderer = if p.taa {
        pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            p.width,
            p.height,
            adapter,
            p.ray_traced_shadows,
        ))
        .map_err(|e| format!("open_offscreen_taa_on_adapter: {e}"))?
    } else {
        pollster::block_on(Renderer::open_offscreen_on_adapter(
            p.width,
            p.height,
            adapter,
            p.ray_traced_shadows,
        ))
        .map_err(|e| format!("open_offscreen_on_adapter: {e}"))?
    };
    if p.ray_traced_shadows {
        let _ = renderer.set_ray_traced_skylight_samples(if p.taa { 4 } else { 32 });
        let _ = renderer.set_ray_traced_reflections(1);
    }
    renderer.set_visbuffer_enabled(true);
    renderer.set_snapshot_default_ground(true);
    let _ = renderer.configure_virtual_texturing(VTexBudgetConfig::default());
    Ok(Box::new(renderer))
}

/// Either an already opened renderer or the recipe for opening one on first use.
pub(crate) struct HostRenderer {
    slot: OnceCell<Box<Renderer>>,
    params: Option<LazyParams>,
}

impl HostRenderer {
    pub(crate) fn ready(renderer: Box<Renderer>) -> Self {
        let slot = OnceCell::new();
        let _ = slot.set(renderer);
        Self {
            slot,
            params: None,
        }
    }

    pub(crate) fn deferred(params: LazyParams) -> Self {
        Self {
            slot: OnceCell::new(),
            params: Some(params),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.slot.get().is_some()
    }

    fn get(&self) -> &Renderer {
        self.slot.get_or_init(|| {
            let params = self
                .params
                .as_ref()
                .expect("a renderer slot is either filled or has open parameters");
            aether_render::startup::mark("host_renderer_opened_on_demand");
            open_host_renderer(params).unwrap_or_else(|e| {
                eprintln!("aether-host: deferred renderer open failed ({e}); using the stub");
                Box::new(Renderer::stub(params.width, params.height))
            })
        })
    }
}

impl Deref for HostRenderer {
    type Target = Renderer;
    fn deref(&self) -> &Renderer {
        self.get()
    }
}

impl DerefMut for HostRenderer {
    fn deref_mut(&mut self) -> &mut Renderer {
        self.get();
        self.slot
            .get_mut()
            .expect("slot was filled by the call above")
    }
}
