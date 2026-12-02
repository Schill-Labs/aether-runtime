/*
 * Aether Engine — Cross-Platform AAA/AAAA Platform Abstraction Layer (PAL) C ABI
 *
 * Clean-room, NDA-free C ABI bridging Aether Engine's Rust core (`aether-core`, `aether-render`)
 * to native platform SDKs under NDA:
 *   - Windows / Linux PC: DX12 (DXR 1.1) / Vulkan 1.3
 *   - macOS / iOS (Apple Silicon): Metal 3 + MetalFX (see `platforms/apple/`)
 *   - Xbox Series X | S: Microsoft GDK Direct3D 12.X + DirectStorage
 *   - PlayStation 5 / PS5 Pro: Sony AGC / GNM-Next + Kraken I/O + PSSR
 *   - Nintendo Switch / Switch 2: NVN / NVN2 / Vulkan + handheld/docked mode switching
 */

#ifndef AETHER_PLATFORM_ABI_H
#define AETHER_PLATFORM_ABI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum AetherPlatformId {
    AETHER_PLATFORM_PC_DX12_ULTRA = 0,
    AETHER_PLATFORM_PC_VULKAN_ULTRA = 1,
    AETHER_PLATFORM_PC_MIN_SPEC = 2,
    AETHER_PLATFORM_MAC_APPLE_SILICON = 3,
    AETHER_PLATFORM_XBOX_SERIES_X = 4,
    AETHER_PLATFORM_XBOX_SERIES_S = 5,
    AETHER_PLATFORM_PLAYSTATION_5 = 6,
    AETHER_PLATFORM_PLAYSTATION_5_PRO = 7,
    AETHER_PLATFORM_SWITCH_DOCKED = 8,
    AETHER_PLATFORM_SWITCH_HANDHELD = 9,
    AETHER_PLATFORM_SWITCH2_DOCKED = 10,
    AETHER_PLATFORM_SWITCH2_HANDHELD = 11
} AetherPlatformId;

typedef struct AetherPlatformBudget {
    uint32_t output_width;
    uint32_t output_height;
    uint32_t target_fps;
    float min_render_scale;
    float default_render_scale;
    uint32_t max_vram_mb;
    uint32_t max_ram_mb;
    uint32_t hardware_rt_enabled;
    uint32_t mesh_shaders_enabled;
    uint32_t rt_skylight_rays;
    uint32_t rt_reflection_rays;
    float meshlet_pixel_error;
    uint32_t cloud_steps;
    uint32_t restir_candidates;
    uint32_t max_dynamic_lights;
} AetherPlatformBudget;

typedef struct AetherSwapchainHooks {
    void* native_device;        /* ID3D12Device* / VkDevice / id<MTLDevice> / AGC / NVNdevice* */
    void* native_command_queue; /* ID3D12CommandQueue* / VkQueue / id<MTLCommandQueue> */
    void* native_surface;       /* HWND / CAMetalLayer* / CoreWindow* / NVNwindow* */
    uint32_t width;
    uint32_t height;
    uint32_t hdr10_enabled;
    uint32_t vrr_enabled;       /* Variable Refresh Rate (HDMI 2.1 / FreeSync / G-Sync / ProMotion) */
} AetherSwapchainHooks;

typedef struct AetherAsyncIoRequest {
    const char* asset_path;
    uint64_t byte_offset;
    uint64_t byte_length;
    void* dst_gpu_or_cpu_ptr;
    uint32_t compression_codec; /* 0 = none, 1 = Zstd, 2 = GDeflate/DirectStorage, 3 = Kraken */
} AetherAsyncIoRequest;

/* Platform bridge callbacks implemented by each console/desktop NDA shell. */
typedef struct AetherPlatformBridge {
    AetherPlatformId platform_id;
    int32_t (*query_budget)(AetherPlatformId id, AetherPlatformBudget* out_budget);
    int32_t (*submit_async_io)(const AetherAsyncIoRequest* req, uint64_t* out_fence_id);
    int32_t (*poll_async_io)(uint64_t fence_id);
    int32_t (*is_docked_mode)(void); /* For Switch / Switch 2 hot-dock dynamic resolution switching */
    void    (*set_haptics)(uint32_t player_idx, float low_freq, float high_freq, float duration_s);
} AetherPlatformBridge;

#ifdef __cplusplus
}
#endif

#endif /* AETHER_PLATFORM_ABI_H */
