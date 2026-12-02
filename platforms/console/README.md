# Aether Engine — Cross-Platform AAA/AAAA Console & Desktop Targets

Aether Engine targets all major next-gen gaming hardware from a unified pure-Rust core (`aether-core` + `aether-render` + `aether-host`) paired with clean-room, NDA-free platform bridges:

| Platform Target | Graphics API | Hardware RT | Virtualized Meshlets | Upscaler | Target Output & FPS | Memory Budget (VRAM / RAM) |
| --- | --- | --- | --- | --- | --- | --- |
| **PC (DX12 Ultra)** | Direct3D 12 (SM 6.6 + DXR 1.1) | Yes (Inline `RayQuery`) | Yes (`Compute + MultiDrawIndirectCount`) | DLSS / FSR / XeSS / AetherSR | 4K @ 120 FPS | 12 GB / 24 GB |
| **PC (Vulkan Ultra)** | Vulkan 1.3 (`VK_KHR_ray_query`) | Yes (`VK_KHR_ray_query`) | Yes (`Compute + MultiDrawIndirectCount`) | AetherSR / FSR / DLSS / XeSS | 4K @ 120 FPS | 12 GB / 24 GB |
| **PC Min-Spec / Steam Deck** | DX12 / Vulkan 1.2 | Hybrid IBL + SSR | Yes (1.8 px LOD cut) | AetherSR Perf / FSR | 1280×800 @ 60 FPS | 4 GB / 10 GB |
| **Mac (Apple Silicon)** | Metal 3 (`platforms/apple/`) | Yes (Metal RT) | Yes (Metal Mesh/Compute) | MetalFX Temporal / AetherSR | 3024×1964 @ 60 FPS | 12 GB Unified / 16 GB |
| **Xbox Series X** | GDK Direct3D 12.X (DXR 1.1) | Yes (DXR 1.1) | Yes (1.2 px LOD cut) | AetherSR Quality / FSR | 4K @ 60 FPS (DRS 55–100%) | 10 GB / 13.5 GB |
| **Xbox Series S** | GDK Direct3D 12.X (DXR 1.1) | Yes (1-ray GI/Refl) | Yes (1.6 px LOD cut) | AetherSR Balanced / FSR | 1440p @ 60 FPS (DRS 50–100%) | 6.5 GB / 8 GB |
| **PlayStation 5** | Sony AGC / GNM-Next | Yes (HW RT) | Yes (1.2 px LOD cut) | AetherSR Quality / FSR | 4K @ 60 FPS (DRS 55–100%) | 10.2 GB / 12.5 GB |
| **PlayStation 5 Pro** | Sony AGC + PSSR | Yes (4-ray GI + 2-ray Refl) | Yes (1.0 px LOD cut) | PSSR / AetherSR Quality | 4K @ 60 FPS (DRS 65–100%) | 12 GB / 13.7 GB |
| **Nintendo Switch (Docked / Handheld)** | NVN / Vulkan 1.1 | Hybrid IBL + Contact AO | Yes (2.4–2.8 px LOD cut) | AetherSR Performance | 1080p / 720p @ 30 FPS | 1.8–2.0 GB / 3.2 GB |
| **Nintendo Switch 2 (Docked / Handheld)** | NVN2 / Vulkan 1.3 | Yes (1-ray RT GI) | Yes (1.5–1.8 px LOD cut) | DLSS / AetherSR Balanced | 4K / 1080p @ 60 FPS | 5–6 GB / 9.2 GB |

## Closed-Loop Dynamic Resolution & Quality Governor

All targets run `aether_render::platform::FrameBudgetGovernor` against live GPU timestamp measurements (`GpuFrameTime`), smoothly adjusting render scale (`0.50–1.0`), meshlet screen-space pixel error (`1.0–3.5 px`), and volumetric cloud ray-march steps (`8–24`) to hold locked 30 / 60 / 120 FPS without frame-time spikes or popping.

## NDA SDK Integration

Console vendor SDKs (Microsoft GDK, Sony PS5 SDK, Nintendo NX/NX2 SDK) are strictly under NDA and are never checked into public source control. Implement `AetherPlatformBridge` from [`aether_platform_abi.h`](aether_platform_abi.h) inside your licensed studio console shell and link against `libaether_core` + `libaether_render`.
