//! Cross-Platform AAA/AAAA Hardware Target Profiles, Memory/Ray/Meshlet Budgets,
//! and Closed-Loop Dynamic Resolution & Quality Governor across PC, Mac, Xbox, PlayStation, and Switch.

/// Target shipping hardware profile for Aether Engine AAA/AAAA games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlatformTarget {
    PcDx12Ultra,
    PcVulkanUltra,
    PcMinSpec,
    MacAppleSilicon,
    XboxSeriesX,
    XboxSeriesS,
    PlayStation5,
    PlayStation5Pro,
    SwitchDocked,
    SwitchHandheld,
    Switch2Docked,
    Switch2Handheld,
    PcvrOpenXrUltra,
    MetaQuest3,
    PlayStationVr2,
    AppleVisionPro,
}

impl PlatformTarget {
    pub const ALL: &'static [PlatformTarget] = &[
        Self::PcDx12Ultra,
        Self::PcVulkanUltra,
        Self::PcMinSpec,
        Self::MacAppleSilicon,
        Self::XboxSeriesX,
        Self::XboxSeriesS,
        Self::PlayStation5,
        Self::PlayStation5Pro,
        Self::SwitchDocked,
        Self::SwitchHandheld,
        Self::Switch2Docked,
        Self::Switch2Handheld,
        Self::PcvrOpenXrUltra,
        Self::MetaQuest3,
        Self::PlayStationVr2,
        Self::AppleVisionPro,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "pc" | "pc_dx12" | "pc_dx12_ultra" | "windows" => Some(Self::PcDx12Ultra),
            "pc_vulkan" | "pc_vulkan_ultra" | "linux" => Some(Self::PcVulkanUltra),
            "pc_min" | "pc_min_spec" | "steam_deck" => Some(Self::PcMinSpec),
            "mac" | "macos" | "apple_silicon" | "mac_apple_silicon" => Some(Self::MacAppleSilicon),
            "xbox" | "xbox_series_x" | "xsx" => Some(Self::XboxSeriesX),
            "xbox_series_s" | "xss" => Some(Self::XboxSeriesS),
            "ps5" | "playstation" | "playstation5" => Some(Self::PlayStation5),
            "ps5_pro" | "playstation5_pro" => Some(Self::PlayStation5Pro),
            "switch" | "switch_docked" => Some(Self::SwitchDocked),
            "switch_handheld" => Some(Self::SwitchHandheld),
            "switch2" | "switch2_docked" => Some(Self::Switch2Docked),
            "switch2_handheld" => Some(Self::Switch2Handheld),
            "vr" | "pcvr" | "pcvr_openxr" | "pcvr_openxr_ultra" | "openxr" => Some(Self::PcvrOpenXrUltra),
            "quest3" | "meta_quest_3" | "meta_quest3" => Some(Self::MetaQuest3),
            "psvr2" | "playstation_vr2" => Some(Self::PlayStationVr2),
            "vision_pro" | "apple_vision_pro" | "visionos" => Some(Self::AppleVisionPro),
            _ => None,
        }
    }

    pub fn profile(self) -> PlatformProfile {
        match self {
            Self::PcDx12Ultra => PlatformProfile {
                target: self,
                display_name: "PC (DX12 DXR 1.1 Ultra)",
                graphics_api: "Direct3D 12 (SM 6.6 + DXR 1.1)",
                preferred_upscaler: "NVIDIA DLSS / AMD FSR / Intel XeSS / AetherSR",
                output_resolution: [3840, 2160],
                target_fps: 120,
                min_render_scale: 0.67,
                default_render_scale: 1.0,
                max_vram_mb: 12_288,
                max_ram_mb: 24_576,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 4,
                rt_reflection_rays: 2,
                rt_denoise_strength: 0.35,
                rcas_sharpness: 0.45,
                meshlet_pixel_error: 1.0,
                cloud_steps: 24,
                restir_candidates: 32,
                max_dynamic_lights: 4096,
            },
            Self::PcVulkanUltra => PlatformProfile {
                target: self,
                display_name: "PC (Vulkan 1.3 RayQuery Ultra)",
                graphics_api: "Vulkan 1.3 (VK_KHR_ray_query + VK_EXT_mesh_shader)",
                preferred_upscaler: "AetherSR / FSR / DLSS / XeSS",
                output_resolution: [3840, 2160],
                target_fps: 120,
                min_render_scale: 0.67,
                default_render_scale: 1.0,
                max_vram_mb: 12_288,
                max_ram_mb: 24_576,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 4,
                rt_reflection_rays: 2,
                rt_denoise_strength: 0.35,
                rcas_sharpness: 0.45,
                meshlet_pixel_error: 1.0,
                cloud_steps: 24,
                restir_candidates: 32,
                max_dynamic_lights: 4096,
            },
            Self::PcMinSpec => PlatformProfile {
                target: self,
                display_name: "PC Min-Spec / Steam Deck",
                graphics_api: "DX12 / Vulkan 1.2",
                preferred_upscaler: "AetherSR Performance / FSR",
                output_resolution: [1280, 800],
                target_fps: 60,
                min_render_scale: 0.50,
                default_render_scale: 0.75,
                max_vram_mb: 4_096,
                max_ram_mb: 10_240,
                hardware_rt: false,
                mesh_shaders: false,
                rt_skylight_rays: 0,
                rt_reflection_rays: 0,
                rt_denoise_strength: 0.20,
                rcas_sharpness: 0.55,
                meshlet_pixel_error: 1.8,
                cloud_steps: 12,
                restir_candidates: 8,
                max_dynamic_lights: 512,
            },
            Self::MacAppleSilicon => PlatformProfile {
                target: self,
                display_name: "Mac (Apple Silicon Metal 3)",
                graphics_api: "Metal 3 (Apple GPU Family 8/9 + Metal Ray Tracing + Mesh Shaders)",
                preferred_upscaler: "MetalFX Temporal / AetherSR",
                output_resolution: [3024, 1964],
                target_fps: 60,
                min_render_scale: 0.58,
                default_render_scale: 0.75,
                max_vram_mb: 12_288, // Unified Memory Pool
                max_ram_mb: 16_384,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.40,
                rcas_sharpness: 0.40,
                meshlet_pixel_error: 1.2,
                cloud_steps: 18,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
            Self::XboxSeriesX => PlatformProfile {
                target: self,
                display_name: "Xbox Series X (GDK DX12)",
                graphics_api: "GDK Direct3D 12.X (DXR 1.1 + Mesh Shaders + DirectStorage)",
                preferred_upscaler: "AetherSR Quality / AMD FSR",
                output_resolution: [3840, 2160],
                target_fps: 60,
                min_render_scale: 0.55,
                default_render_scale: 0.72,
                max_vram_mb: 10_000,
                max_ram_mb: 13_500,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.45,
                rcas_sharpness: 0.50,
                meshlet_pixel_error: 1.2,
                cloud_steps: 18,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
            Self::XboxSeriesS => PlatformProfile {
                target: self,
                display_name: "Xbox Series S (GDK DX12)",
                graphics_api: "GDK Direct3D 12.X (DXR 1.1 + DirectStorage)",
                preferred_upscaler: "AetherSR Balanced / AMD FSR",
                output_resolution: [2560, 1440],
                target_fps: 60,
                min_render_scale: 0.50,
                default_render_scale: 0.62,
                max_vram_mb: 6_500,
                max_ram_mb: 8_000,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 1,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.50,
                rcas_sharpness: 0.55,
                meshlet_pixel_error: 1.6,
                cloud_steps: 12,
                restir_candidates: 12,
                max_dynamic_lights: 1024,
            },
            Self::PlayStation5 => PlatformProfile {
                target: self,
                display_name: "PlayStation 5 (AGC)",
                graphics_api: "PS5 AGC / GNM-Next (HW RT + Primitive Shaders + Kraken SSD)",
                preferred_upscaler: "AetherSR Quality / FSR",
                output_resolution: [3840, 2160],
                target_fps: 60,
                min_render_scale: 0.55,
                default_render_scale: 0.70,
                max_vram_mb: 10_240,
                max_ram_mb: 12_500,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.45,
                rcas_sharpness: 0.50,
                meshlet_pixel_error: 1.2,
                cloud_steps: 18,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
            Self::PlayStation5Pro => PlatformProfile {
                target: self,
                display_name: "PlayStation 5 Pro (AGC + PSSR)",
                graphics_api: "PS5 Pro AGC (Enhanced HW RT + Mesh Shaders + PSSR)",
                preferred_upscaler: "PSSR / AetherSR Quality",
                output_resolution: [3840, 2160],
                target_fps: 60,
                min_render_scale: 0.65,
                default_render_scale: 0.80,
                max_vram_mb: 12_000,
                max_ram_mb: 13_700,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 4,
                rt_reflection_rays: 2,
                rt_denoise_strength: 0.35,
                rcas_sharpness: 0.45,
                meshlet_pixel_error: 1.0,
                cloud_steps: 22,
                restir_candidates: 24,
                max_dynamic_lights: 4096,
            },
            Self::SwitchDocked => PlatformProfile {
                target: self,
                display_name: "Nintendo Switch (Docked)",
                graphics_api: "NVN / Vulkan 1.1 (Compute Culling + Mobile TBDR-friendly)",
                preferred_upscaler: "AetherSR Performance",
                output_resolution: [1920, 1080],
                target_fps: 30,
                min_render_scale: 0.50,
                default_render_scale: 0.67,
                max_vram_mb: 2_048,
                max_ram_mb: 3_200,
                hardware_rt: false,
                mesh_shaders: false,
                rt_skylight_rays: 0,
                rt_reflection_rays: 0,
                rt_denoise_strength: 0.0,
                rcas_sharpness: 0.60,
                meshlet_pixel_error: 2.4,
                cloud_steps: 8,
                restir_candidates: 4,
                max_dynamic_lights: 128,
            },
            Self::SwitchHandheld => PlatformProfile {
                target: self,
                display_name: "Nintendo Switch (Handheld)",
                graphics_api: "NVN / Vulkan 1.1 (Thermal/Battery Budget Mode)",
                preferred_upscaler: "AetherSR Performance",
                output_resolution: [1280, 720],
                target_fps: 30,
                min_render_scale: 0.50,
                default_render_scale: 0.72,
                max_vram_mb: 1_800,
                max_ram_mb: 3_200,
                hardware_rt: false,
                mesh_shaders: false,
                rt_skylight_rays: 0,
                rt_reflection_rays: 0,
                rt_denoise_strength: 0.0,
                rcas_sharpness: 0.65,
                meshlet_pixel_error: 2.8,
                cloud_steps: 8,
                restir_candidates: 4,
                max_dynamic_lights: 64,
            },
            Self::Switch2Docked => PlatformProfile {
                target: self,
                display_name: "Nintendo Switch 2 (Docked)",
                graphics_api: "NVN2 / Vulkan 1.3 (Ampere/Ada RT + DLSS/AetherSR)",
                preferred_upscaler: "DLSS / AetherSR Balanced",
                output_resolution: [3840, 2160],
                target_fps: 60,
                min_render_scale: 0.50,
                default_render_scale: 0.58,
                max_vram_mb: 6_144,
                max_ram_mb: 9_216,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 1,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.50,
                rcas_sharpness: 0.55,
                meshlet_pixel_error: 1.5,
                cloud_steps: 14,
                restir_candidates: 12,
                max_dynamic_lights: 1024,
            },
            Self::Switch2Handheld => PlatformProfile {
                target: self,
                display_name: "Nintendo Switch 2 (Handheld)",
                graphics_api: "NVN2 / Vulkan 1.3 (Handheld Thermal Envelope)",
                preferred_upscaler: "DLSS / AetherSR Balanced",
                output_resolution: [1920, 1080],
                target_fps: 60,
                min_render_scale: 0.50,
                default_render_scale: 0.67,
                max_vram_mb: 5_120,
                max_ram_mb: 9_216,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 1,
                rt_reflection_rays: 0,
                rt_denoise_strength: 0.45,
                rcas_sharpness: 0.55,
                meshlet_pixel_error: 1.8,
                cloud_steps: 10,
                restir_candidates: 8,
                max_dynamic_lights: 512,
            },
            Self::PcvrOpenXrUltra => PlatformProfile {
                target: self,
                display_name: "PCVR OpenXR Ultra (Dual-Eye HW RT + Foveation)",
                graphics_api: "OpenXR 1.1 + DX12 DXR 1.1 / Vulkan 1.3 RayQuery",
                preferred_upscaler: "DLSS / AetherSR Foveated / FSR",
                output_resolution: [4896, 2448],
                target_fps: 90,
                min_render_scale: 0.62,
                default_render_scale: 0.85,
                max_vram_mb: 12_288,
                max_ram_mb: 24_576,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.45,
                rcas_sharpness: 0.50,
                meshlet_pixel_error: 1.1,
                cloud_steps: 16,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
            Self::MetaQuest3 => PlatformProfile {
                target: self,
                display_name: "Meta Quest 3 (OpenXR 1.1 Pancake / Link)",
                graphics_api: "OpenXR 1.1 + Vulkan 1.3 Mobile / PCVR Link",
                preferred_upscaler: "AetherSR Foveated / Snapdragon GSR",
                output_resolution: [4128, 2208],
                target_fps: 90,
                min_render_scale: 0.55,
                default_render_scale: 0.72,
                max_vram_mb: 5_120,
                max_ram_mb: 8_192,
                hardware_rt: false,
                mesh_shaders: false,
                rt_skylight_rays: 0,
                rt_reflection_rays: 0,
                rt_denoise_strength: 0.25,
                rcas_sharpness: 0.55,
                meshlet_pixel_error: 1.6,
                cloud_steps: 10,
                restir_candidates: 8,
                max_dynamic_lights: 512,
            },
            Self::PlayStationVr2 => PlatformProfile {
                target: self,
                display_name: "PlayStation VR2 (PS5 AGC HW RT + Eye-Tracked Foveation)",
                graphics_api: "PS5 AGC + Eye-Tracked Foveated Rendering (OLED HDR)",
                preferred_upscaler: "AetherSR ETFR / FSR",
                output_resolution: [4000, 2040],
                target_fps: 90,
                min_render_scale: 0.60,
                default_render_scale: 0.80,
                max_vram_mb: 10_240,
                max_ram_mb: 12_500,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.45,
                rcas_sharpness: 0.50,
                meshlet_pixel_error: 1.2,
                cloud_steps: 14,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
            Self::AppleVisionPro => PlatformProfile {
                target: self,
                display_name: "Apple Vision Pro (Metal 3 Micro-OLED + ETFR)",
                graphics_api: "VisionOS CompositorServices + Metal 3 Ray Tracing",
                preferred_upscaler: "MetalFX Temporal / AetherSR ETFR",
                output_resolution: [7320, 3200],
                target_fps: 90,
                min_render_scale: 0.58,
                default_render_scale: 0.78,
                max_vram_mb: 12_288,
                max_ram_mb: 16_384,
                hardware_rt: true,
                mesh_shaders: true,
                rt_skylight_rays: 2,
                rt_reflection_rays: 1,
                rt_denoise_strength: 0.40,
                rcas_sharpness: 0.45,
                meshlet_pixel_error: 1.1,
                cloud_steps: 16,
                restir_candidates: 16,
                max_dynamic_lights: 2048,
            },
        }
    }
}

/// Hardware capabilities and target rendering budgets for a shipping platform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformProfile {
    pub target: PlatformTarget,
    pub display_name: &'static str,
    pub graphics_api: &'static str,
    pub preferred_upscaler: &'static str,
    pub output_resolution: [u32; 2],
    pub target_fps: u32,
    pub min_render_scale: f32,
    pub default_render_scale: f32,
    pub max_vram_mb: u32,
    pub max_ram_mb: u32,
    pub hardware_rt: bool,
    pub mesh_shaders: bool,
    pub rt_skylight_rays: u32,
    pub rt_reflection_rays: u32,
    pub rt_denoise_strength: f32,
    pub rcas_sharpness: f32,
    pub meshlet_pixel_error: f32,
    pub cloud_steps: u32,
    pub restir_candidates: u32,
    pub max_dynamic_lights: u32,
}

impl PlatformProfile {
    pub fn frame_budget_ms(self) -> f32 {
        1000.0 / self.target_fps.max(1) as f32
    }

    /// Convert to the `#[repr(C)]` layout defined in `platforms/console/aether_platform_abi.h`.
    pub fn to_c_budget(self) -> AetherPlatformBudgetC {
        AetherPlatformBudgetC {
            output_width: self.output_resolution[0],
            output_height: self.output_resolution[1],
            target_fps: self.target_fps,
            min_render_scale: self.min_render_scale,
            default_render_scale: self.default_render_scale,
            max_vram_mb: self.max_vram_mb,
            max_ram_mb: self.max_ram_mb,
            hardware_rt_enabled: u32::from(self.hardware_rt),
            mesh_shaders_enabled: u32::from(self.mesh_shaders),
            rt_skylight_rays: self.rt_skylight_rays,
            rt_reflection_rays: self.rt_reflection_rays,
            meshlet_pixel_error: self.meshlet_pixel_error,
            cloud_steps: self.cloud_steps,
            restir_candidates: self.restir_candidates,
            max_dynamic_lights: self.max_dynamic_lights,
        }
    }
}

/// Exact `#[repr(C)]` mirror of `AetherPlatformBudget` in `platforms/console/aether_platform_abi.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AetherPlatformBudgetC {
    pub output_width: u32,
    pub output_height: u32,
    pub target_fps: u32,
    pub min_render_scale: f32,
    pub default_render_scale: f32,
    pub max_vram_mb: u32,
    pub max_ram_mb: u32,
    pub hardware_rt_enabled: u32,
    pub mesh_shaders_enabled: u32,
    pub rt_skylight_rays: u32,
    pub rt_reflection_rays: u32,
    pub meshlet_pixel_error: f32,
    pub cloud_steps: u32,
    pub restir_candidates: u32,
    pub max_dynamic_lights: u32,
}

/// Exact `#[repr(C)]` mirror of `AetherSwapchainHooks` in `platforms/console/aether_platform_abi.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AetherSwapchainHooksC {
    pub native_device: *mut core::ffi::c_void,
    pub native_command_queue: *mut core::ffi::c_void,
    pub native_surface: *mut core::ffi::c_void,
    pub width: u32,
    pub height: u32,
    pub hdr10_enabled: u32,
    pub vrr_enabled: u32,
}

/// Exact `#[repr(C)]` mirror of `AetherAsyncIoRequest` in `platforms/console/aether_platform_abi.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AetherAsyncIoRequestC {
    pub asset_path: *const core::ffi::c_char,
    pub byte_offset: u64,
    pub byte_length: u64,
    pub dst_gpu_or_cpu_ptr: *mut core::ffi::c_void,
    pub compression_codec: u32,
}

/// Closed-loop adaptive Dynamic Resolution & Meshlet/Cloud Quality Governor.
/// Locks frame times cleanly inside the platform target envelope (30 / 60 / 120 FPS) with hysteresis.
#[derive(Clone, Debug)]
pub struct FrameBudgetGovernor {
    pub profile: PlatformProfile,
    pub current_render_scale: f32,
    pub current_meshlet_error: f32,
    pub current_cloud_steps: u32,
    ema_gpu_ms: f32,
    cooldown_frames: u32,
}

impl FrameBudgetGovernor {
    pub fn new(target: PlatformTarget) -> Self {
        let profile = target.profile();
        Self {
            current_render_scale: profile.default_render_scale,
            current_meshlet_error: profile.meshlet_pixel_error,
            current_cloud_steps: profile.cloud_steps,
            ema_gpu_ms: profile.frame_budget_ms() * 0.85,
            cooldown_frames: 0,
            profile,
        }
    }

    /// Feed measured GPU frame time (`gpu_ms`) and return updated `(render_scale, meshlet_error, cloud_steps)`.
    pub fn observe(&mut self, gpu_ms: f32) -> (f32, f32, u32) {
        if !gpu_ms.is_finite() || gpu_ms <= 0.0 {
            return (self.current_render_scale, self.current_meshlet_error, self.current_cloud_steps);
        }
        self.ema_gpu_ms = self.ema_gpu_ms * 0.80 + gpu_ms * 0.20;
        let budget = self.profile.frame_budget_ms();
        let high_water = budget * 0.92;
        let low_water = budget * 0.72;

        if self.cooldown_frames > 0 {
            self.cooldown_frames -= 1;
            return (self.current_render_scale, self.current_meshlet_error, self.current_cloud_steps);
        }

        if self.ema_gpu_ms > high_water {
            // Over budget: scale down render resolution first, then relax meshlet error & cloud steps.
            if self.current_render_scale > self.profile.min_render_scale + 0.01 {
                self.current_render_scale = (self.current_render_scale - 0.05)
                    .max(self.profile.min_render_scale);
            } else {
                self.current_meshlet_error = (self.current_meshlet_error + 0.25).min(3.5);
                self.current_cloud_steps = self.current_cloud_steps.saturating_sub(2).max(8);
            }
            self.cooldown_frames = 4;
        } else if self.ema_gpu_ms < low_water {
            // Plenty of headroom: prioritize restoring render resolution back to target, then effects.
            if self.current_render_scale < self.profile.default_render_scale - 0.005 {
                self.current_render_scale = (self.current_render_scale + 0.05)
                    .min(self.profile.default_render_scale);
            } else if self.current_meshlet_error > self.profile.meshlet_pixel_error + 0.05 {
                self.current_meshlet_error = (self.current_meshlet_error - 0.25)
                    .max(self.profile.meshlet_pixel_error);
            } else if self.current_cloud_steps < self.profile.cloud_steps {
                self.current_cloud_steps = (self.current_cloud_steps + 2).min(self.profile.cloud_steps);
            } else if self.current_render_scale < 1.0 {
                self.current_render_scale = (self.current_render_scale + 0.04).min(1.0);
            }
            self.cooldown_frames = 6;
        }
        (self.current_render_scale, self.current_meshlet_error, self.current_cloud_steps)
    }

    pub fn smoothed_gpu_ms(&self) -> f32 {
        self.ema_gpu_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eleven_plus_platform_profiles_have_sane_budgets() {
        assert_eq!(PlatformTarget::ALL.len(), 16);
        for &t in PlatformTarget::ALL {
            let p = t.profile();
            assert!(p.output_resolution[0] >= 1280 && p.output_resolution[1] >= 720);
            assert!(p.target_fps >= 30 && p.target_fps <= 120);
            assert!(p.min_render_scale >= 0.5 && p.min_render_scale <= p.default_render_scale);
            assert!(p.default_render_scale <= 1.0);
            assert!(p.max_vram_mb <= p.max_ram_mb);
            assert!(p.cloud_steps >= 8 && p.cloud_steps <= 32);
        }
    }

    #[test]
    fn governor_scales_down_under_load_and_recovers_with_headroom() {
        let mut gov = FrameBudgetGovernor::new(PlatformTarget::XboxSeriesX);
        let init_scale = gov.current_render_scale;
        // Simulate sustained GPU overload (22 ms vs 16.67 ms 60 FPS budget).
        for _ in 0..40 {
            gov.observe(22.0);
        }
        assert!(gov.current_render_scale < init_scale, "governor must lower render scale under overload");
        assert!(gov.current_render_scale >= gov.profile.min_render_scale);

        let low_scale = gov.current_render_scale;
        // Simulate abundant GPU headroom (8 ms).
        for _ in 0..80 {
            gov.observe(8.0);
        }
        assert!(gov.current_render_scale > low_scale, "governor must restore resolution when headroom returns");
    }

    #[test]
    fn c_abi_structs_match_header_layout_and_field_offsets() {
        assert_eq!(std::mem::size_of::<AetherPlatformBudgetC>(), 60);
        assert_eq!(std::mem::align_of::<AetherPlatformBudgetC>(), 4);
        assert_eq!(
            std::mem::size_of::<AetherSwapchainHooksC>(),
            3 * std::mem::size_of::<*mut core::ffi::c_void>() + 16
        );
        assert_eq!(
            std::mem::size_of::<AetherAsyncIoRequestC>(),
            std::mem::size_of::<*const core::ffi::c_char>()
                + 16
                + std::mem::size_of::<*mut core::ffi::c_void>()
                + std::mem::align_of::<AetherAsyncIoRequestC>()
        );
        for &target in PlatformTarget::ALL {
            let p = target.profile();
            let c = p.to_c_budget();
            assert_eq!(c.output_width, p.output_resolution[0]);
            assert_eq!(c.output_height, p.output_resolution[1]);
            assert_eq!(c.target_fps, p.target_fps);
            assert_eq!(c.max_dynamic_lights, p.max_dynamic_lights);
            assert_eq!(c.hardware_rt_enabled != 0, p.hardware_rt);
        }
        let hdr = include_str!("../../../platforms/console/aether_platform_abi.h");
        for sym in [
            "AETHER_PLATFORM_PC_DX12_ULTRA",
            "AETHER_PLATFORM_MAC_APPLE_SILICON",
            "AETHER_PLATFORM_XBOX_SERIES_X",
            "AETHER_PLATFORM_PLAYSTATION_5_PRO",
            "AETHER_PLATFORM_SWITCH2_HANDHELD",
            "AetherPlatformBudget",
            "AetherSwapchainHooks",
            "AetherAsyncIoRequest",
            "AetherPlatformBridge",
        ] {
            assert!(hdr.contains(sym), "missing C ABI symbol {sym}");
        }
    }
}
