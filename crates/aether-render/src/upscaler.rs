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
                if let Some(p1) = dir.parent() {
                    roots.push(p1.join("sdks"));
                    if let Some(p2) = p1.parent() {
                        roots.push(p2.join("sdks"));
                    }
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.join("sdks"));
            if let Some(parent) = cwd.parent() {
                roots.push(parent.join("sdks"));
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
}
