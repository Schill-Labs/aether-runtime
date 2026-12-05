//! Unified Hardware Upscaling, Frame Generation & Graphics Quality Presets.
//!
//! Automatically detects optional zero-royalty vendor SDK DLLs beside the executable,
//! under `AETHER_SDK_DIR`, or in workspace `../sdks/`:
//! - NVIDIA DLSS 3.10 (`nvngx_dlss.dll`) + Streamline DLSS-G & Reflex (`sl.interposer.dll`, `nvngx_dlssg.dll`, `sl.reflex.dll`)
//! - AMD FidelityFX FSR 2.4 (`amd_fidelityfx_loader_dx12.dll`, `amd_fidelityfx_framegeneration_dx12.dll`)
//! - Intel XeSS 3.0 (`libxess.dll`, `libxess_fg.dll`)
//!
//! Always provides built-in zero-DLL **Aether TSR** (Catmull-Rom Temporal Super Resolution + RCAS)
//! and **`AetherFrameGen`** on every DX12/Vulkan/Metal GPU.

use std::path::{Path, PathBuf};

/// One-click end-to-end graphics preset coordinating RT, GI, Reflections, Sky, CinemaPost & Upscaling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsPreset {
    /// Full Unreal-surpassing real-time cinema stack: HW RT Shadows + Multi-Bounce RT-GI +
    /// RT Glossy Reflections (SVGF) + RTAO + Volumetric RT God-Rays + Bruneton Sky +
    /// CinemaPost (Auto-Exposure, Karis Bloom, Anamorphic, SSSS, AgX) + VisBuffer + TSR/DLSS.
    #[default]
    UltraCinema,
    /// Unbiased 4-bounce hardware ray-traced progressive path tracer + CinemaPost AgX.
    PathTracer,
    /// High-FPS hardware RT Shadows + RT-GI + RT Reflections + CinemaPost AgX + Quality upscaling.
    HighRt,
    /// Balanced raster + TAA + Bruneton Sky + CinemaPost Bloom/AgX at 75% TSR.
    Balanced,
    /// Maximum framerate mode (67% TSR + RCAS sharpening, lightweight post).
    Performance,
}

impl GraphicsPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UltraCinema => "ultra_cinema",
            Self::PathTracer => "path_tracer",
            Self::HighRt => "high_rt",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ultra" | "ultra_cinema" | "ultracinema" | "cinema" | "cinematic" => Some(Self::UltraCinema),
            "pt" | "pathtrace" | "path_tracer" | "pathtracer" => Some(Self::PathTracer),
            "high" | "high_rt" | "highrt" | "rt" => Some(Self::HighRt),
            "balanced" | "medium" | "default" => Some(Self::Balanced),
            "perf" | "performance" | "fast" | "low" => Some(Self::Performance),
            _ => None,
        }
    }
}

/// Active temporal upscaling backend selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpscalerMode {
    /// Auto-select best available hardware upscaler (DLSS on NVIDIA -> FSR/XeSS -> built-in TSR).
    #[default]
    Auto,
    /// Built-in pure-Rust Catmull-Rom Temporal Super Resolution + RCAS sharpening.
    TsrNative,
    /// NVIDIA DLSS Super Resolution (`nvngx_dlss.dll`).
    NvidiaDlss,
    /// AMD FidelityFX FSR 2.4 (`amd_fidelityfx_loader_dx12.dll`).
    AmdFsr,
    /// Intel XeSS 3.0 (`libxess.dll`).
    IntelXess,
}

impl UpscalerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::TsrNative => "tsr_native",
            Self::NvidiaDlss => "nvidia_dlss",
            Self::AmdFsr => "amd_fsr",
            Self::IntelXess => "intel_xess",
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "tsr" | "tsr_native" | "taau" | "native" => Some(Self::TsrNative),
            "dlss" | "nvidia" | "nvidia_dlss" => Some(Self::NvidiaDlss),
            "fsr" | "amd" | "amd_fsr" => Some(Self::AmdFsr),
            "xess" | "intel" | "intel_xess" => Some(Self::IntelXess),
            _ => None,
        }
    }
}

/// Resolution scaling tier for temporal super resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpscaleQuality {
    #[default]
    Native,
    Dlaa,
    Quality,
    Balanced,
    Performance,
    UltraPerformance,
}

impl UpscaleQuality {
    pub fn render_scale(self) -> f32 {
        match self {
            Self::Native | Self::Dlaa => 1.0,
            Self::Quality => 0.67,
            Self::Balanced => 0.58,
            Self::Performance => 0.50,
            Self::UltraPerformance => 0.35,
        }
    }

    pub fn rcas_sharpness(self) -> f32 {
        match self {
            Self::Native => 0.12,
            Self::Dlaa => 0.18,
            Self::Quality => 0.30,
            Self::Balanced => 0.38,
            Self::Performance => 0.45,
            Self::UltraPerformance => 0.55,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Dlaa => "dlaa",
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::UltraPerformance => "ultra_performance",
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "native" | "100%" => Some(Self::Native),
            "dlaa" => Some(Self::Dlaa),
            "quality" | "67%" => Some(Self::Quality),
            "balanced" | "58%" => Some(Self::Balanced),
            "performance" | "perf" | "50%" => Some(Self::Performance),
            "ultra_performance" | "ultra_perf" | "35%" => Some(Self::UltraPerformance),
            _ => None,
        }
    }
}

/// Frame generation backend selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameGenMode {
    #[default]
    Off,
    Auto,
    AetherFg,
    NvidiaDlssG,
    AmdFsrFg,
    IntelXessFg,
}

impl FrameGenMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::AetherFg => "aether_fg",
            Self::NvidiaDlssG => "nvidia_dlss_g",
            Self::AmdFsrFg => "amd_fsr_fg",
            Self::IntelXessFg => "intel_xess_fg",
        }
    }

    pub fn parse_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "false" => Some(Self::Off),
            "auto" | "on" | "true" | "2x" => Some(Self::Auto),
            "aether" | "aether_fg" => Some(Self::AetherFg),
            "dlss_g" | "dlssg" | "nvidia_dlss_g" => Some(Self::NvidiaDlssG),
            "fsr_fg" | "amd_fsr_fg" => Some(Self::AmdFsrFg),
            "xess_fg" | "intel_xess_fg" => Some(Self::IntelXessFg),
            _ => None,
        }
    }
}

/// Runtime upscaling and frame generation configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpscalerConfig {
    pub mode: UpscalerMode,
    pub quality: UpscaleQuality,
    pub frame_gen: FrameGenMode,
}

/// Discovered runtime upscaler and frame-generation DLL capabilities on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpscalerCapabilities {
    pub tsr_native_available: bool,
    pub aether_fg_available: bool,
    pub dlss_dll: Option<PathBuf>,
    pub sl_interposer_dll: Option<PathBuf>,
    pub dlssg_dll: Option<PathBuf>,
    pub reflex_dll: Option<PathBuf>,
    pub fsr_dll: Option<PathBuf>,
    pub fsr_fg_dll: Option<PathBuf>,
    pub xess_dll: Option<PathBuf>,
    pub xess_fg_dll: Option<PathBuf>,
}

impl UpscalerCapabilities {
    /// Probe standard runtime and SDK directories for optional vendor upscaler / framegen DLLs.
    pub fn detect() -> Self {
        let mut roots = Vec::<PathBuf>::new();
        if let Ok(env_dir) = std::env::var("AETHER_SDK_DIR") {
            let p = PathBuf::from(env_dir);
            if p.is_dir() {
                roots.push(p);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.to_path_buf());
                let mut cur = dir;
                for _ in 0..4 {
                    if let Some(p) = cur.parent() {
                        roots.push(p.join("sdks"));
                        cur = p;
                    } else {
                        break;
                    }
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.join("sdks"));
            let mut cur = cwd.as_path();
            for _ in 0..4 {
                if let Some(p) = cur.parent() {
                    roots.push(p.join("sdks"));
                    cur = p;
                } else {
                    break;
                }
            }
        }

        let find = |rel_candidates: &[&str]| -> Option<PathBuf> {
            for root in &roots {
                for rel in rel_candidates {
                    let cand = root.join(rel);
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
            None
        };

        Self {
            tsr_native_available: true,
            aether_fg_available: true,
            dlss_dll: find(&[
                "nvngx_dlss.dll",
                "aether-nvidia-dlss-sdk-310.9.16/lib/Windows_x86_64/rel/nvngx_dlss.dll",
                "aether-nvidia-streamline-sdk-2.14.16/bin/x64/nvngx_dlss.dll",
            ]),
            sl_interposer_dll: find(&[
                "sl.interposer.dll",
                "aether-nvidia-streamline-sdk-2.14.16/bin/x64/sl.interposer.dll",
            ]),
            dlssg_dll: find(&[
                "nvngx_dlssg.dll",
                "aether-nvidia-streamline-sdk-2.14.16/bin/x64/nvngx_dlssg.dll",
            ]),
            reflex_dll: find(&[
                "sl.reflex.dll",
                "aether-nvidia-streamline-sdk-2.14.16/bin/x64/sl.reflex.dll",
            ]),
            fsr_dll: find(&[
                "amd_fidelityfx_loader_dx12.dll",
                "aether-amd-fsr-sdk-2.4.0/signedbin/amd_fidelityfx_loader_dx12.dll",
            ]),
            fsr_fg_dll: find(&[
                "amd_fidelityfx_framegeneration_dx12.dll",
                "aether-amd-fsr-sdk-2.4.0/signedbin/amd_fidelityfx_framegeneration_dx12.dll",
            ]),
            xess_dll: find(&[
                "libxess.dll",
                "aether-intel-xess-sdk-3.0.2/bin/libxess.dll",
            ]),
            xess_fg_dll: find(&[
                "libxess_fg.dll",
                "aether-intel-xess-sdk-3.0.2/bin/libxess_fg.dll",
            ]),
        }
    }

    pub fn resolved_upscaler(&self, requested: UpscalerMode, vendor_id: u32) -> UpscalerMode {
        match requested {
            UpscalerMode::Auto => {
                if vendor_id == 0x10de && self.dlss_dll.is_some() {
                    UpscalerMode::NvidiaDlss
                } else if self.fsr_dll.is_some() {
                    UpscalerMode::AmdFsr
                } else if self.xess_dll.is_some() {
                    UpscalerMode::IntelXess
                } else {
                    UpscalerMode::TsrNative
                }
            }
            UpscalerMode::NvidiaDlss if self.dlss_dll.is_some() => UpscalerMode::NvidiaDlss,
            UpscalerMode::AmdFsr if self.fsr_dll.is_some() => UpscalerMode::AmdFsr,
            UpscalerMode::IntelXess if self.xess_dll.is_some() => UpscalerMode::IntelXess,
            _ => UpscalerMode::TsrNative,
        }
    }

    pub fn resolved_frame_gen(&self, requested: FrameGenMode, vendor_id: u32) -> FrameGenMode {
        match requested {
            FrameGenMode::Off => FrameGenMode::Off,
            FrameGenMode::Auto => {
                if vendor_id == 0x10de && self.dlssg_dll.is_some() {
                    FrameGenMode::NvidiaDlssG
                } else if self.fsr_fg_dll.is_some() {
                    FrameGenMode::AmdFsrFg
                } else if self.xess_fg_dll.is_some() {
                    FrameGenMode::IntelXessFg
                } else {
                    FrameGenMode::AetherFg
                }
            }
            FrameGenMode::NvidiaDlssG if self.dlssg_dll.is_some() => FrameGenMode::NvidiaDlssG,
            FrameGenMode::AmdFsrFg if self.fsr_fg_dll.is_some() => FrameGenMode::AmdFsrFg,
            FrameGenMode::IntelXessFg if self.xess_fg_dll.is_some() => FrameGenMode::IntelXessFg,
            _ => FrameGenMode::AetherFg,
        }
    }

    pub fn path_str(p: &Option<PathBuf>) -> Option<&str> {
        p.as_deref().and_then(Path::to_str)
    }
}

/// Live runtime telemetry for the active upscaler & frame-generation pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUpscalerTelemetry {
    pub active_backend: &'static str,
    pub hardware_accelerated: bool,
    pub dll_loaded: bool,
    pub provider_version: String,
    pub dispatches_executed: u64,
    pub input_extent: [u32; 2],
    pub output_extent: [u32; 2],
    pub render_scale: f32,
    pub frame_gen_backend: &'static str,
    pub frame_gen_active: bool,
}

/// Live Windows DX12 native upscaler session (DLSS 3.10 Streamline / AMD FSR 2.4 / Intel XeSS 3.0)
/// with automatic fallback to built-in Aether TSR.
#[cfg(all(windows, feature = "vendor-upscalers"))]
pub(crate) enum NativeUpscalerBackend {
    NvidiaDlss(Box<crate::native_dlss_dx12::NativeDlssDx12>),
    AmdFsr(Box<crate::native_fsr_dx12::NativeFsrDx12>),
    IntelXess {
        xess: Box<crate::intel_xess::IntelXess>,
        output_view: wgpu::TextureView,
    },
    TsrFallback,
}

#[cfg(all(windows, feature = "vendor-upscalers"))]
pub(crate) struct ActiveNativeUpscaler {
    pub key: (UpscalerMode, UpscaleQuality, [u32; 2], [u32; 2]),
    pub backend: NativeUpscalerBackend,
    pub backend_name: &'static str,
    pub provider_version: String,
    pub dispatches_executed: u64,
    pub last_error: Option<String>,
}

#[cfg(all(windows, feature = "vendor-upscalers"))]
impl ActiveNativeUpscaler {
    pub fn open_for(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cfg: UpscalerConfig,
        input_extent: [u32; 2],
        output_extent: [u32; 2],
    ) -> Self {
        let key = (cfg.mode, cfg.quality, input_extent, output_extent);
        let info = device.adapter_info();
        if info.backend != wgpu::Backend::Dx12
            || cfg.mode == UpscalerMode::TsrNative
            || input_extent[0] < 32
            || input_extent[1] < 32
            || input_extent[0] > output_extent[0]
            || input_extent[1] > output_extent[1]
        {
            return Self::tsr_fallback(key, None);
        }

        let caps = UpscalerCapabilities::detect();
        let order: Vec<UpscalerMode> = match cfg.mode {
            UpscalerMode::Auto => {
                let mut v = Vec::new();
                if info.vendor == 0x10de {
                    v.push(UpscalerMode::NvidiaDlss);
                }
                v.push(UpscalerMode::AmdFsr);
                v.push(UpscalerMode::IntelXess);
                v
            }
            other => vec![other],
        };

        let mut last_err = None;
        for candidate in order {
            match candidate {
                UpscalerMode::NvidiaDlss => {
                    if let Some(sl_dll) = &caps.sl_interposer_dll {
                        match crate::native_dlss_dx12::NativeDlssDx12::open(
                            device,
                            queue,
                            sl_dll,
                            input_extent,
                            output_extent,
                            cfg.quality,
                        ) {
                            Ok(dlss) => {
                                let ver = dlss.version_string().to_string();
                                return Self {
                                    key,
                                    backend: NativeUpscalerBackend::NvidiaDlss(Box::new(dlss)),
                                    backend_name: "nvidia_dlss_3.10",
                                    provider_version: ver,
                                    dispatches_executed: 0,
                                    last_error: None,
                                };
                            }
                            Err(e) => last_err = Some(e),
                        }
                    }
                }
                UpscalerMode::AmdFsr => {
                    if let Some(fsr_dll) = &caps.fsr_dll {
                        match crate::native_fsr_dx12::NativeFsrDx12::open(
                            device,
                            queue,
                            fsr_dll,
                            input_extent,
                            output_extent,
                        ) {
                            Ok(fsr) => {
                                let ver = fsr.provider().to_string();
                                return Self {
                                    key,
                                    backend: NativeUpscalerBackend::AmdFsr(Box::new(fsr)),
                                    backend_name: "amd_fsr_2.4",
                                    provider_version: ver,
                                    dispatches_executed: 0,
                                    last_error: None,
                                };
                            }
                            Err(e) => last_err = Some(e),
                        }
                    }
                }
                UpscalerMode::IntelXess => {
                    if let Some(xess_dll) = &caps.xess_dll {
                        match crate::intel_xess::IntelXess::open(
                            device,
                            queue,
                            xess_dll,
                            output_extent,
                        ) {
                            Ok(xess) if xess.input_extent() == input_extent => {
                                let v = xess.version();
                                let ver = format!("Intel XeSS {}.{}.{}", v[0], v[1], v[2]);
                                let output_view = xess.output().create_view(&Default::default());
                                return Self {
                                    key,
                                    backend: NativeUpscalerBackend::IntelXess {
                                        xess: Box::new(xess),
                                        output_view,
                                    },
                                    backend_name: "intel_xess_3.0",
                                    provider_version: ver,
                                    dispatches_executed: 0,
                                    last_error: None,
                                };
                            }
                            Ok(_) => {
                                last_err = Some("XeSS input extent mismatch for current render scale".to_string());
                            }
                            Err(e) => last_err = Some(e.to_string()),
                        }
                    }
                }
                _ => {}
            }
        }
        Self::tsr_fallback(key, last_err)
    }

    pub fn tsr_fallback(
        key: (UpscalerMode, UpscaleQuality, [u32; 2], [u32; 2]),
        last_error: Option<String>,
    ) -> Self {
        Self {
            key,
            backend: NativeUpscalerBackend::TsrFallback,
            backend_name: "aether_tsr_rcas",
            provider_version: "Aether TSR + RCAS".to_string(),
            dispatches_executed: 0,
            last_error,
        }
    }

    pub fn is_native_dll(&self) -> bool {
        !matches!(self.backend, NativeUpscalerBackend::TsrFallback)
    }

    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        match &self.backend {
            NativeUpscalerBackend::NvidiaDlss(d) => Some(d.output_view()),
            NativeUpscalerBackend::AmdFsr(f) => Some(f.output_view()),
            NativeUpscalerBackend::IntelXess { output_view, .. } => Some(output_view),
            NativeUpscalerBackend::TsrFallback => None,
        }
    }

    pub fn dispatch(
        &mut self,
        frame: crate::TemporalFrame<'_>,
        prev_view_proj: glam::Mat4,
        view_proj: glam::Mat4,
        elapsed_ms: f32,
        sharpness: f32,
    ) -> Result<(), String> {
        let res = match &mut self.backend {
            NativeUpscalerBackend::NvidiaDlss(d) => d.dispatch(frame, prev_view_proj, view_proj),
            NativeUpscalerBackend::AmdFsr(f) => f.dispatch(frame, elapsed_ms, sharpness),
            NativeUpscalerBackend::IntelXess { xess, .. } => {
                unsafe { xess.dispatch(frame) }.map_err(|e| e.to_string())
            }
            NativeUpscalerBackend::TsrFallback => Err("tsr fallback".to_string()),
        };
        match res {
            Ok(()) => {
                self.dispatches_executed = self.dispatches_executed.saturating_add(1);
                Ok(())
            }
            Err(e) => {
                self.last_error = Some(e.clone());
                self.backend = NativeUpscalerBackend::TsrFallback;
                self.backend_name = "aether_tsr_rcas";
                self.provider_version = "Aether TSR + RCAS".to_string();
                Err(e)
            }
        }
    }
}

/// Coordinates runtime vendor upscaler SDK resolution (XeSS 3.0 / DLSS 3.10 / FSR 2.4)
/// with built-in zero-DLL Aether Catmull-Rom TSR + RCAS fallback.
#[derive(Clone, Debug)]
pub struct RuntimeUpscalerBridge {
    capabilities: UpscalerCapabilities,
    vendor_id: u32,
    is_dx12: bool,
    config: UpscalerConfig,
    xess_runtime_ready: bool,
}

impl RuntimeUpscalerBridge {
    pub fn new(vendor_id: u32, is_dx12: bool) -> Self {
        let capabilities = UpscalerCapabilities::detect();
        let xess_runtime_ready = is_dx12 && capabilities.xess_dll.is_some();
        Self {
            capabilities,
            vendor_id,
            is_dx12,
            config: UpscalerConfig::default(),
            xess_runtime_ready,
        }
    }

    pub fn capabilities(&self) -> &UpscalerCapabilities {
        &self.capabilities
    }

    pub fn config(&self) -> UpscalerConfig {
        self.config
    }

    pub fn set_config(&mut self, cfg: UpscalerConfig) {
        self.config = cfg;
    }

    pub fn active_backend_name(&self) -> &'static str {
        let resolved = self
            .capabilities
            .resolved_upscaler(self.config.mode, self.vendor_id);
        match resolved {
            UpscalerMode::NvidiaDlss if self.is_dx12 => "nvidia_dlss_3.10",
            UpscalerMode::AmdFsr if self.is_dx12 => "amd_fsr_2.4",
            UpscalerMode::IntelXess if self.xess_runtime_ready => "intel_xess_3.0",
            _ => "aether_tsr_rcas",
        }
    }

    pub fn telemetry(&self, input_extent: [u32; 2], output_extent: [u32; 2]) -> RuntimeUpscalerTelemetry {
        let backend = self.active_backend_name();
        let fg = self
            .capabilities
            .resolved_frame_gen(self.config.frame_gen, self.vendor_id);
        RuntimeUpscalerTelemetry {
            active_backend: backend,
            hardware_accelerated: backend != "aether_tsr_rcas",
            dll_loaded: false,
            provider_version: "Aether TSR + RCAS".to_string(),
            dispatches_executed: 0,
            input_extent,
            output_extent,
            render_scale: self.config.quality.render_scale(),
            frame_gen_backend: fg.as_str(),
            frame_gen_active: fg != FrameGenMode::Off,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_and_upscaler_parsing_roundtrips() {
        assert_eq!(GraphicsPreset::parse_name("ultra_cinema"), Some(GraphicsPreset::UltraCinema));
        assert_eq!(GraphicsPreset::parse_name("pathtrace"), Some(GraphicsPreset::PathTracer));
        assert_eq!(GraphicsPreset::parse_name("high_rt"), Some(GraphicsPreset::HighRt));
        assert_eq!(UpscalerMode::parse_name("dlss"), Some(UpscalerMode::NvidiaDlss));
        assert_eq!(UpscaleQuality::Quality.render_scale(), 0.67);
        assert_eq!(FrameGenMode::parse_name("2x"), Some(FrameGenMode::Auto));
    }

    #[test]
    fn upscaler_runtime_bridge_reports_telemetry() {
        let mut bridge = RuntimeUpscalerBridge::new(0x10de, true);
        bridge.set_config(UpscalerConfig {
            mode: UpscalerMode::Auto,
            quality: UpscaleQuality::Quality,
            frame_gen: FrameGenMode::Auto,
        });
        let tel = bridge.telemetry([1280, 720], [1920, 1080]);
        assert_eq!(tel.input_extent, [1280, 720]);
        assert_eq!(tel.output_extent, [1920, 1080]);
        assert!((tel.render_scale - 0.67).abs() < 1e-4);
        assert!(tel.frame_gen_active);
        assert!(!tel.active_backend.is_empty());
    }

    #[cfg(all(windows, feature = "vendor-upscalers"))]
    fn assert_rgba16f_has_nonzero_finite_pixels(bytes: &[u8], label: &str) {
        assert!(!bytes.is_empty(), "{label}: empty output buffer");
        let mut nonzero = 0usize;
        for px in bytes.as_chunks::<8>().0 {
            let r = half::f16::from_le_bytes([px[0], px[1]]).to_f32();
            let g = half::f16::from_le_bytes([px[2], px[3]]).to_f32();
            let b = half::f16::from_le_bytes([px[4], px[5]]).to_f32();
            assert!(r.is_finite() && g.is_finite() && b.is_finite(), "{label}: non-finite HDR output");
            if r.abs() + g.abs() + b.abs() > 1e-4 {
                nonzero += 1;
            }
        }
        assert!(nonzero > 0, "{label}: expected non-zero HDR pixels");
    }

    #[cfg(all(windows, feature = "vendor-upscalers"))]
    #[test]
    fn native_fsr_dx12_live_dll_dispatch() {
        let caps = UpscalerCapabilities::detect();
        let Some(fsr_dll) = caps.fsr_dll else {
            return;
        };
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })).ok() else {
            return;
        };
        let (mut renderer, mut fsr) = pollster::block_on(crate::Renderer::open_temporal_with(
            &adapter,
            |device, queue| {
                let fsr = crate::native_fsr_dx12::NativeFsrDx12::open(
                    device,
                    queue,
                    &fsr_dll,
                    [320, 180],
                    [640, 360],
                )
                .map_err(crate::RenderError::Temporal)?;
                Ok(([320, 180], fsr))
            },
        ))
        .expect("open DX12 temporal renderer + AMD FSR 2.4 DLL");
        assert!(!fsr.provider().is_empty());
        renderer
            .set_temporal_scene(
                crate::Camera::default(),
                &[crate::TemporalInstance {
                    id: 1,
                    mesh: crate::MeshInstance::metal_cube([0.0, 0.0, 0.0], 1.5, [0.95, 0.78, 0.30]),
                }],
            )
            .expect("set temporal scene");
        for _ in 0..2 {
            renderer
                .render_temporal(|frame| {
                    fsr.dispatch(frame, 16.6, 0.25)
                        .map_err(crate::RenderError::Temporal)
                })
                .expect("dispatch AMD FSR 2.4");
        }
        let pixels = fsr.capture_rgba16().expect("readback FSR HDR output");
        assert_rgba16f_has_nonzero_finite_pixels(&pixels, "AMD FSR 2.4 DX12");
        println!("LIVE GPU PASS: AMD FSR provider={}", fsr.provider());
    }

    #[cfg(all(windows, feature = "vendor-upscalers"))]
    #[test]
    fn native_xess_dx12_live_dll_dispatch() {
        let caps = UpscalerCapabilities::detect();
        let Some(xess_dll) = caps.xess_dll else {
            return;
        };
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })).ok() else {
            return;
        };
        let (mut renderer, mut xess) = pollster::block_on(crate::Renderer::open_temporal_with(
            &adapter,
            |device, queue| {
                let xess = crate::intel_xess::IntelXess::open(device, queue, &xess_dll, [640, 360])
                    .map_err(|e| crate::RenderError::Temporal(e.to_string()))?;
                Ok((xess.input_extent(), xess))
            },
        ))
        .expect("open DX12 temporal renderer + Intel XeSS 3.0 DLL");
        renderer
            .set_temporal_scene(
                crate::Camera::default(),
                &[crate::TemporalInstance {
                    id: 1,
                    mesh: crate::MeshInstance::metal_cube([0.0, 0.0, 0.0], 1.5, [0.95, 0.78, 0.30]),
                }],
            )
            .expect("set temporal scene");
        for _ in 0..2 {
            renderer
                .render_temporal(|frame| {
                    unsafe { xess.dispatch(frame) }
                        .map_err(|e| crate::RenderError::Temporal(e.to_string()))
                })
                .expect("dispatch Intel XeSS 3.0");
        }
        let pixels = xess.capture_rgba16().expect("readback XeSS HDR output");
        assert_rgba16f_has_nonzero_finite_pixels(&pixels, "Intel XeSS 3.0 DX12");
        println!("LIVE GPU PASS: Intel XeSS version={:?}", xess.version());
    }

    #[cfg(all(windows, feature = "vendor-upscalers"))]
    #[test]
    fn native_dlss_streamline_dx12_live_dll_dispatch() {
        let caps = UpscalerCapabilities::detect();
        let Some(sl_dll) = caps.sl_interposer_dll else {
            return;
        };
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })).ok() else {
            return;
        };
        if adapter.get_info().vendor != 0x10de {
            return;
        }
        let (mut renderer, mut dlss) = pollster::block_on(crate::Renderer::open_temporal_with(
            &adapter,
            |device, queue| {
                let dlss = crate::native_dlss_dx12::NativeDlssDx12::open(
                    device,
                    queue,
                    &sl_dll,
                    [320, 180],
                    [640, 360],
                    UpscaleQuality::Performance,
                )
                .map_err(crate::RenderError::Temporal)?;
                Ok(([320, 180], dlss))
            },
        ))
        .expect("open DX12 temporal renderer + NVIDIA Streamline DLSS 3.10");
        renderer
            .set_temporal_scene(
                crate::Camera::default(),
                &[crate::TemporalInstance {
                    id: 1,
                    mesh: crate::MeshInstance::metal_cube([0.0, 0.0, 0.0], 1.5, [0.95, 0.78, 0.30]),
                }],
            )
            .expect("set temporal scene");
        let vp = glam::Mat4::IDENTITY;
        for _ in 0..2 {
            renderer
                .render_temporal(|frame| {
                    dlss.dispatch(frame, vp, vp)
                        .map_err(crate::RenderError::Temporal)
                })
                .expect("dispatch NVIDIA Streamline DLSS 3.10");
        }
        let pixels = dlss.capture_rgba16().expect("readback DLSS HDR output");
        assert_rgba16f_has_nonzero_finite_pixels(&pixels, "NVIDIA DLSS 3.10 DX12");
        println!("LIVE GPU PASS: NVIDIA Streamline {}", dlss.version_string());
    }
}
