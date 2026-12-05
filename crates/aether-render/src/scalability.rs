//! Scalability presets shared by the player and the editor: `low | medium | high | ultra | auto`.
//!
//! A preset resolves, for the detected GPU, to one [`GraphicsPreset`] plus whether the device must
//! be opened with hardware ray queries. `auto` picks from the adapter class and RT support.

use crate::GraphicsPreset;

/// User-facing quality level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalabilityPreset {
    Low,
    Medium,
    High,
    Ultra,
    #[default]
    Auto,
}

/// A preset resolved against the detected GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalabilityChoice {
    /// The concrete level that was selected (never `Auto`).
    pub level: ScalabilityPreset,
    pub graphics: GraphicsPreset,
    /// Open the device with `EXPERIMENTAL_RAY_QUERY` (only ever true when the GPU supports it).
    pub ray_traced: bool,
}

impl ScalabilityPreset {
    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "performance" | "perf" => Some(Self::Low),
            "medium" | "med" | "balanced" => Some(Self::Medium),
            "high" => Some(Self::High),
            "ultra" | "max" | "epic" | "cinematic" => Some(Self::Ultra),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra => "ultra",
            Self::Auto => "auto",
        }
    }

    /// Resolve against the GPU class and ray-query support. Never requests RT on a GPU without it.
    pub fn resolve(self, device_type: wgpu::DeviceType, rt_capable: bool) -> ScalabilityChoice {
        let level = match self {
            Self::Auto => match device_type {
                wgpu::DeviceType::DiscreteGpu if rt_capable => Self::High,
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::VirtualGpu => Self::Medium,
                wgpu::DeviceType::IntegratedGpu => Self::Medium,
                wgpu::DeviceType::Cpu | wgpu::DeviceType::Other => Self::Low,
            },
            explicit => explicit,
        };
        let (graphics, ray_traced) = match level {
            Self::Low => (GraphicsPreset::Performance, false),
            Self::Medium => (GraphicsPreset::Balanced, false),
            Self::High if rt_capable => (GraphicsPreset::HighRt, true),
            Self::High => (GraphicsPreset::Balanced, false),
            Self::Ultra if rt_capable => (GraphicsPreset::UltraCinema, true),
            Self::Ultra => (GraphicsPreset::Balanced, false),
            Self::Auto => unreachable!("auto is resolved above"),
        };
        ScalabilityChoice { level, graphics, ray_traced }
    }

    /// Resolve against a concrete adapter.
    pub fn resolve_for_adapter(self, adapter: &wgpu::Adapter) -> ScalabilityChoice {
        let rt = adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        self.resolve(adapter.get_info().device_type, rt)
    }

    /// Resolve against the process-wide adapter for `backends` (no adapter: lowest tier).
    pub fn resolve_for_backends(self, backends: wgpu::Backends) -> ScalabilityChoice {
        match crate::shared_adapter(backends) {
            Some(adapter) => self.resolve_for_adapter(&adapter),
            None => self.resolve(wgpu::DeviceType::Other, false),
        }
    }
}

/// Explicit upscaler choice layered over a preset (`--upscaler` / `--upscale-quality`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpscalerOverride {
    pub mode: Option<crate::UpscalerMode>,
    pub quality: Option<crate::UpscaleQuality>,
}

impl crate::Renderer {
    /// Apply an explicit upscaler backend / quality tier on top of the active preset. Unset fields
    /// keep the preset's value; a backend the GPU lacks falls back inside the upscaler bridge.
    pub fn apply_upscaler_override(&mut self, over: UpscalerOverride) {
        if over == UpscalerOverride::default() {
            return;
        }
        let mut cfg = self.upscaler_cfg;
        if let Some(mode) = over.mode {
            cfg.mode = mode;
        }
        if let Some(quality) = over.quality {
            cfg.quality = quality;
        }
        self.set_upscaler_config(cfg);
    }
}

impl crate::Renderer {
    /// Apply a resolved scalability choice (tone map, post, RT effects and upscaler come from the
    /// graphics preset; raster shadow resolution, cascade count and filter from the level).
    /// Identical for the player and the editor.
    pub fn apply_scalability(&mut self, choice: ScalabilityChoice) {
        self.apply_graphics_preset(choice.graphics);
        self.set_shadow_settings(crate::shadow_maps::ShadowSettings::for_level(choice.level.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::DeviceType as D;

    #[test]
    fn parses_names_and_rejects_garbage() {
        assert_eq!(ScalabilityPreset::parse_name("LOW"), Some(ScalabilityPreset::Low));
        assert_eq!(ScalabilityPreset::parse_name(" auto "), Some(ScalabilityPreset::Auto));
        assert_eq!(ScalabilityPreset::parse_name("ultra"), Some(ScalabilityPreset::Ultra));
        assert_eq!(ScalabilityPreset::parse_name("nope"), None);
    }

    #[test]
    fn explicit_levels_map_to_graphics_presets() {
        let c = ScalabilityPreset::Low.resolve(D::DiscreteGpu, true);
        assert_eq!((c.graphics, c.ray_traced), (GraphicsPreset::Performance, false));
        let c = ScalabilityPreset::Medium.resolve(D::DiscreteGpu, true);
        assert_eq!((c.graphics, c.ray_traced), (GraphicsPreset::Balanced, false));
        let c = ScalabilityPreset::High.resolve(D::DiscreteGpu, true);
        assert_eq!((c.graphics, c.ray_traced), (GraphicsPreset::HighRt, true));
        let c = ScalabilityPreset::Ultra.resolve(D::DiscreteGpu, true);
        assert_eq!((c.graphics, c.ray_traced), (GraphicsPreset::UltraCinema, true));
    }

    #[test]
    fn rt_is_never_requested_without_ray_query() {
        for p in [ScalabilityPreset::Low, ScalabilityPreset::Medium, ScalabilityPreset::High, ScalabilityPreset::Ultra, ScalabilityPreset::Auto] {
            for d in [D::DiscreteGpu, D::IntegratedGpu, D::Cpu, D::VirtualGpu, D::Other] {
                assert!(!p.resolve(d, false).ray_traced, "{p:?} {d:?}");
            }
        }
    }

    #[test]
    fn auto_follows_gpu_class() {
        assert_eq!(ScalabilityPreset::Auto.resolve(D::DiscreteGpu, true).level, ScalabilityPreset::High);
        assert_eq!(ScalabilityPreset::Auto.resolve(D::DiscreteGpu, false).level, ScalabilityPreset::Medium);
        assert_eq!(ScalabilityPreset::Auto.resolve(D::IntegratedGpu, false).level, ScalabilityPreset::Medium);
        assert_eq!(ScalabilityPreset::Auto.resolve(D::Cpu, false).level, ScalabilityPreset::Low);
    }
}
