/*
 * Aether Engine — Clean-Room OpenXR 1.1 VR / XR Native C ABI Header
 *
 * Bridges Aether Engine's Rust VR runtime (`aether_core::vr`, `aether_render::vr`)
 * to native OpenXR 1.1 shells across PCVR (SteamVR / Meta Quest Link / Virtual Desktop),
 * Standalone Mobile XR (Meta Quest 3 / Android Vulkan), PlayStation VR2 (PS5 AGC),
 * and Apple VisionOS (Metal 3 CompositorServices).
 */

#ifndef AETHER_OPENXR_ABI_H
#define AETHER_OPENXR_ABI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum AetherXrHeadsetId {
    AETHER_XR_PCVR_ULTRA = 0,
    AETHER_XR_META_QUEST_3 = 1,
    AETHER_XR_PSVR2 = 2,
    AETHER_XR_APPLE_VISION_PRO = 3,
    AETHER_XR_VALVE_INDEX = 4,
    AETHER_XR_BIGSCREEN_BEYOND = 5
} AetherXrHeadsetId;

typedef struct AetherXrFov {
    float angle_left;
    float angle_right;
    float angle_up;
    float angle_down;
} AetherXrFov;

typedef struct AetherXrPose6D {
    float pos[3];
    float quat_xyzw[4];
    float linear_vel[3];
    float angular_vel[3];
} AetherXrPose6D;

typedef struct AetherXrEyeSwapchain {
    void* native_color_texture; /* ID3D12Resource* / VkImage / id<MTLTexture> */
    void* native_depth_texture;
    uint32_t width;
    uint32_t height;
    AetherXrPose6D pose;
    AetherXrFov fov;
} AetherXrEyeSwapchain;

typedef struct AetherXrFoveationState {
    uint32_t eye_tracked;
    float left_fovea_uv[2];
    float right_fovea_uv[2];
    float inner_radius;
    float outer_radius;
} AetherXrFoveationState;

typedef struct AetherXrHand26 {
    uint32_t side; /* 0 = Left, 1 = Right */
    float joint_positions[26][3];
    float joint_quats_xyzw[26][4];
    float trigger;
    float grip;
} AetherXrHand26;

typedef struct AetherXrBridge {
    AetherXrHeadsetId headset_id;
    int32_t (*begin_frame)(int64_t* out_predicted_display_time_ns);
    int32_t (*acquire_eyes)(AetherXrEyeSwapchain* out_left, AetherXrEyeSwapchain* out_right);
    int32_t (*query_foveation)(AetherXrFoveationState* out_foveation);
    int32_t (*query_hands)(AetherXrHand26* out_left, AetherXrHand26* out_right);
    int32_t (*submit_frame)(int64_t display_time_ns, const float atw_delta_4x4[16]);
    void    (*apply_haptics)(uint32_t side, float amplitude, float freq_hz, float duration_s);
} AetherXrBridge;

#ifdef __cplusplus
}
#endif

#endif /* AETHER_OPENXR_ABI_H */
