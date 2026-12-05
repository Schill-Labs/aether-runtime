//! Clean-room OpenXR 1.0/1.1 Runtime Discovery, Dynamic `openxr_loader.dll` C-ABI FFI Loader,
//! DX12/Vulkan `wgpu::hal` Swapchain Interop, and Graceful Headless/Mock Stereo Session Fallback.
//!
//! Zero external OpenXR SDK link-time dependency: dynamically loads `openxr_loader.dll` via Win32
//! `kernel32` (`LoadLibraryW` / `LoadLibraryExW` / `GetProcAddress` / `FreeLibrary`), resolves
//! `xrGetInstanceProcAddr`, dispatches all OpenXR 1.0/1.1 C-ABI entrypoints, and falls back cleanly
//! to `OpenXrSessionMode::HeadlessMock` when no OpenXR runtime or physical HMD is available.

use crate::vr::{VrOpticsConfig, VrOutputMode};
use crate::RenderError;
use glam::{Mat4, Quat, Vec3};
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;

// ============================================================================
// Backwards-Compatible Runtime Discovery (`probe_openxr_runtime`)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenXrRuntimeStatus {
    pub api_version: &'static str,
    pub active_runtime_json: Option<String>,
    pub loader_dll_found: bool,
    pub loader_path: Option<String>,
    pub simulation_fallback: bool,
}

fn candidate_loader_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(custom) = std::env::var("AETHER_OPENXR_LOADER") {
        if !custom.is_empty() {
            v.push(PathBuf::from(custom));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(windows)]
            v.push(dir.join("openxr_loader.dll"));
            #[cfg(target_os = "linux")]
            v.push(dir.join("libopenxr_loader.so"));
        }
    }
    #[cfg(windows)]
    {
        v.push(PathBuf::from(r"C:\Windows\System32\openxr_loader.dll"));
        if let Ok(pf) = std::env::var("ProgramFiles") {
            v.push(PathBuf::from(&pf).join(r"OpenXR\openxr_loader.dll"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        v.push(PathBuf::from("/usr/lib/libopenxr_loader.so"));
        v.push(PathBuf::from("/usr/lib/x86_64-linux-gnu/libopenxr_loader.so"));
    }
    v
}

/// Probe the host system for an active OpenXR 1.1 runtime and loader library.
pub fn probe_openxr_runtime() -> OpenXrRuntimeStatus {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut active_runtime_json = std::env::var("XR_RUNTIME_JSON").ok().filter(|s| !s.is_empty());

    #[cfg(windows)]
    if active_runtime_json.is_none() {
        if let Ok(output) = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Khronos\OpenXR\1",
                "/v",
                "ActiveRuntime",
            ])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    if line.contains("ActiveRuntime") {
                        if let Some(pos) = line.find("REG_SZ") {
                            let val = line[pos + 6..].trim();
                            if !val.is_empty() {
                                active_runtime_json = Some(val.to_string());
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    let mut loader_path: Option<String> = None;
    for p in candidate_loader_paths() {
        if p.is_file() {
            loader_path = Some(p.display().to_string());
            break;
        }
    }

    let loader_dll_found = loader_path.is_some();
    let simulation_fallback = active_runtime_json.is_none() || !loader_dll_found;
    OpenXrRuntimeStatus {
        api_version: "1.1",
        active_runtime_json,
        loader_dll_found,
        loader_path,
        simulation_fallback,
    }
}

// ============================================================================
// Khronos OpenXR 1.0 / 1.1 C-ABI Handles, Constants & #[repr(C)] Types
// ============================================================================

pub type XrVersion = u64;
pub type XrFlags64 = u64;
pub type XrBool32 = u32;
pub type XrTime = i64;
pub type XrDuration = i64;

pub const XR_NULL_HANDLE: usize = 0;
pub const XR_NULL_SYSTEM_ID: u64 = 0;
pub const XR_NULL_PATH: u64 = 0;
pub const XR_INFINITE_DURATION: XrDuration = 0x7FFF_FFFF_FFFF_FFFF;
pub const XR_TRUE: XrBool32 = 1;
pub const XR_FALSE: XrBool32 = 0;
pub const XR_MAX_APPLICATION_NAME_SIZE: usize = 128;
pub const XR_MAX_ENGINE_NAME_SIZE: usize = 128;
pub const XR_MAX_EXTENSION_NAME_SIZE: usize = 128;
pub const XR_MAX_SYSTEM_NAME_SIZE: usize = 256;
pub const XR_MAX_ACTION_SET_NAME_SIZE: usize = 64;
pub const XR_MAX_LOCALIZED_ACTION_SET_NAME_SIZE: usize = 128;
pub const XR_MAX_ACTION_NAME_SIZE: usize = 64;
pub const XR_MAX_LOCALIZED_ACTION_NAME_SIZE: usize = 128;

#[inline]
pub const fn xr_make_version(major: u64, minor: u64, patch: u64) -> XrVersion {
    ((major & 0xFFFF) << 48) | ((minor & 0xFFFF) << 32) | (patch & 0xFFFF_FFFF)
}

pub const XR_API_VERSION_1_0: XrVersion = xr_make_version(1, 0, 34);
pub const XR_API_VERSION_1_1: XrVersion = xr_make_version(1, 1, 0);

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrInstance(pub usize);
impl XrInstance {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrSession(pub usize);
impl XrSession {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrSpace(pub usize);
impl XrSpace {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrSwapchain(pub usize);
impl XrSwapchain {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrActionSet(pub usize);
impl XrActionSet {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrAction(pub usize);
impl XrAction {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrSystemId(pub u64);
impl XrSystemId {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrPath(pub u64);
impl XrPath {
    pub const NULL: Self = Self(0);
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrResult(pub i32);

impl XrResult {
    pub const SUCCESS: Self = Self(0);
    pub const TIMEOUT_EXPIRED: Self = Self(1);
    pub const SESSION_LOSS_PENDING: Self = Self(3);
    pub const EVENT_UNAVAILABLE: Self = Self(4);
    pub const FRAME_DISCARDED: Self = Self(9);
    pub const ERROR_VALIDATION_FAILURE: Self = Self(-1);
    pub const ERROR_RUNTIME_FAILURE: Self = Self(-2);
    pub const ERROR_OUT_OF_MEMORY: Self = Self(-3);
    pub const ERROR_API_VERSION_UNSUPPORTED: Self = Self(-4);
    pub const ERROR_SIZE_INSUFFICIENT: Self = Self(-11);
    pub const ERROR_HANDLE_INVALID: Self = Self(-12);
    pub const ERROR_INSTANCE_LOST: Self = Self(-13);
    pub const ERROR_SESSION_RUNNING: Self = Self(-14);
    pub const ERROR_SESSION_NOT_RUNNING: Self = Self(-16);
    pub const ERROR_SESSION_LOST: Self = Self(-17);
    pub const ERROR_SYSTEM_INVALID: Self = Self(-18);
    pub const ERROR_EXTENSION_NOT_PRESENT: Self = Self(-27);
    pub const ERROR_FORM_FACTOR_UNAVAILABLE: Self = Self(-35);
    pub const ERROR_RUNTIME_UNAVAILABLE: Self = Self(-51);

    #[inline]
    pub const fn is_ok(self) -> bool {
        self.0 >= 0
    }
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrStructureType(pub i32);

impl XrStructureType {
    pub const UNKNOWN: Self = Self(0);
    pub const EXTENSION_PROPERTIES: Self = Self(2);
    pub const INSTANCE_CREATE_INFO: Self = Self(3);
    pub const SYSTEM_GET_INFO: Self = Self(4);
    pub const SYSTEM_PROPERTIES: Self = Self(5);
    pub const VIEW_LOCATE_INFO: Self = Self(6);
    pub const VIEW: Self = Self(7);
    pub const SESSION_CREATE_INFO: Self = Self(8);
    pub const SWAPCHAIN_CREATE_INFO: Self = Self(9);
    pub const SESSION_BEGIN_INFO: Self = Self(10);
    pub const VIEW_STATE: Self = Self(11);
    pub const FRAME_END_INFO: Self = Self(12);
    pub const EVENT_DATA_BUFFER: Self = Self(16);
    pub const EVENT_DATA_SESSION_STATE_CHANGED: Self = Self(18);
    pub const ACTION_STATE_BOOLEAN: Self = Self(23);
    pub const ACTION_STATE_FLOAT: Self = Self(24);
    pub const ACTION_STATE_VECTOR2F: Self = Self(25);
    pub const ACTION_STATE_POSE: Self = Self(27);
    pub const ACTION_SET_CREATE_INFO: Self = Self(28);
    pub const ACTION_CREATE_INFO: Self = Self(29);
    pub const FRAME_WAIT_INFO: Self = Self(33);
    pub const COMPOSITION_LAYER_PROJECTION: Self = Self(35);
    pub const REFERENCE_SPACE_CREATE_INFO: Self = Self(37);
    pub const ACTION_SPACE_CREATE_INFO: Self = Self(38);
    pub const VIEW_CONFIGURATION_VIEW: Self = Self(41);
    pub const SPACE_LOCATION: Self = Self(42);
    pub const FRAME_STATE: Self = Self(44);
    pub const FRAME_BEGIN_INFO: Self = Self(46);
    pub const COMPOSITION_LAYER_PROJECTION_VIEW: Self = Self(48);
    pub const INTERACTION_PROFILE_SUGGESTED_BINDING: Self = Self(51);
    pub const SWAPCHAIN_IMAGE_ACQUIRE_INFO: Self = Self(55);
    pub const SWAPCHAIN_IMAGE_WAIT_INFO: Self = Self(56);
    pub const SWAPCHAIN_IMAGE_RELEASE_INFO: Self = Self(57);
    pub const ACTION_STATE_GET_INFO: Self = Self(58);
    pub const SESSION_ACTION_SETS_ATTACH_INFO: Self = Self(60);
    pub const ACTIONS_SYNC_INFO: Self = Self(61);
    pub const GRAPHICS_BINDING_VULKAN_KHR: Self = Self(1_000_025_000);
    pub const SWAPCHAIN_IMAGE_VULKAN_KHR: Self = Self(1_000_025_001);
    pub const GRAPHICS_REQUIREMENTS_VULKAN_KHR: Self = Self(1_000_025_002);
    pub const GRAPHICS_BINDING_D3D12_KHR: Self = Self(1_000_028_000);
    pub const SWAPCHAIN_IMAGE_D3D12_KHR: Self = Self(1_000_028_001);
    pub const GRAPHICS_REQUIREMENTS_D3D12_KHR: Self = Self(1_000_028_002);
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrFormFactor {
    HeadMountedDisplay = 1,
    HandheldDisplay = 2,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrViewConfigurationType {
    PrimaryMono = 1,
    PrimaryStereo = 2,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrEnvironmentBlendMode {
    Opaque = 1,
    Additive = 2,
    AlphaBlend = 3,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrReferenceSpaceType {
    View = 1,
    Local = 2,
    Stage = 3,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrActionType {
    BooleanInput = 1,
    FloatInput = 2,
    Vector2fInput = 3,
    PoseInput = 4,
    VibrationOutput = 100,
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XrSessionState(pub i32);

impl XrSessionState {
    pub const UNKNOWN: Self = Self(0);
    pub const IDLE: Self = Self(1);
    pub const READY: Self = Self(2);
    pub const SYNCHRONIZED: Self = Self(3);
    pub const VISIBLE: Self = Self(4);
    pub const FOCUSED: Self = Self(5);
    pub const STOPPING: Self = Self(6);
    pub const LOSS_PENDING: Self = Self(7);
    pub const EXITING: Self = Self(8);
}

pub const XR_SWAPCHAIN_USAGE_COLOR_ATTACHMENT_BIT: XrFlags64 = 0x1;
pub const XR_SWAPCHAIN_USAGE_TRANSFER_DST_BIT: XrFlags64 = 0x10;
pub const XR_SWAPCHAIN_USAGE_SAMPLED_BIT: XrFlags64 = 0x20;

pub const XR_SPACE_LOCATION_ORIENTATION_VALID_BIT: XrFlags64 = 0x1;
pub const XR_SPACE_LOCATION_POSITION_VALID_BIT: XrFlags64 = 0x2;
pub const XR_VIEW_STATE_ORIENTATION_VALID_BIT: XrFlags64 = 0x1;
pub const XR_VIEW_STATE_POSITION_VALID_BIT: XrFlags64 = 0x2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XrQuaternionf {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XrVector3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XrVector2f {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XrPosef {
    pub orientation: XrQuaternionf,
    pub position: XrVector3f,
}

impl Default for XrPosef {
    fn default() -> Self {
        Self {
            orientation: XrQuaternionf {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            },
            position: XrVector3f::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct XrFovf {
    pub angle_left: f32,
    pub angle_right: f32,
    pub angle_up: f32,
    pub angle_down: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrOffset2Di {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrExtent2Di {
    pub width: i32,
    pub height: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrRect2Di {
    pub offset: XrOffset2Di,
    pub extent: XrExtent2Di,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrExtensionProperties {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub extension_name: [c_char; XR_MAX_EXTENSION_NAME_SIZE],
    pub extension_version: u32,
}

impl Default for XrExtensionProperties {
    fn default() -> Self {
        Self {
            ty: XrStructureType::EXTENSION_PROPERTIES,
            next: std::ptr::null_mut(),
            extension_name: [0; XR_MAX_EXTENSION_NAME_SIZE],
            extension_version: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrApplicationInfo {
    pub application_name: [c_char; XR_MAX_APPLICATION_NAME_SIZE],
    pub application_version: u32,
    pub engine_name: [c_char; XR_MAX_ENGINE_NAME_SIZE],
    pub engine_version: u32,
    pub api_version: XrVersion,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrInstanceCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub create_flags: XrFlags64,
    pub application_info: XrApplicationInfo,
    pub enabled_api_layer_count: u32,
    pub enabled_api_layer_names: *const *const c_char,
    pub enabled_extension_count: u32,
    pub enabled_extension_names: *const *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSystemGetInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub form_factor: XrFormFactor,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct XrSystemGraphicsProperties {
    pub max_swapchain_image_height: u32,
    pub max_swapchain_image_width: u32,
    pub max_layer_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct XrSystemTrackingProperties {
    pub orientation_tracking: XrBool32,
    pub position_tracking: XrBool32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSystemProperties {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub system_id: XrSystemId,
    pub vendor_id: u32,
    pub system_name: [c_char; XR_MAX_SYSTEM_NAME_SIZE],
    pub graphics_properties: XrSystemGraphicsProperties,
    pub tracking_properties: XrSystemTrackingProperties,
}

impl Default for XrSystemProperties {
    fn default() -> Self {
        Self {
            ty: XrStructureType::SYSTEM_PROPERTIES,
            next: std::ptr::null_mut(),
            system_id: XrSystemId::NULL,
            vendor_id: 0,
            system_name: [0; XR_MAX_SYSTEM_NAME_SIZE],
            graphics_properties: XrSystemGraphicsProperties::default(),
            tracking_properties: XrSystemTrackingProperties::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrViewConfigurationView {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub recommended_image_rect_width: u32,
    pub max_image_rect_width: u32,
    pub recommended_image_rect_height: u32,
    pub max_image_rect_height: u32,
    pub recommended_swapchain_sample_count: u32,
    pub max_swapchain_sample_count: u32,
}

impl Default for XrViewConfigurationView {
    fn default() -> Self {
        Self {
            ty: XrStructureType::VIEW_CONFIGURATION_VIEW,
            next: std::ptr::null_mut(),
            recommended_image_rect_width: 0,
            max_image_rect_width: 0,
            recommended_image_rect_height: 0,
            max_image_rect_height: 0,
            recommended_swapchain_sample_count: 1,
            max_swapchain_sample_count: 1,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSessionCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub create_flags: XrFlags64,
    pub system_id: XrSystemId,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSessionBeginInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub primary_view_configuration_type: XrViewConfigurationType,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrReferenceSpaceCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub reference_space_type: XrReferenceSpaceType,
    pub pose_in_reference_space: XrPosef,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionSpaceCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub action: XrAction,
    pub subaction_path: XrPath,
    pub pose_in_action_space: XrPosef,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSpaceLocation {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub location_flags: XrFlags64,
    pub pose: XrPosef,
}

impl Default for XrSpaceLocation {
    fn default() -> Self {
        Self {
            ty: XrStructureType::SPACE_LOCATION,
            next: std::ptr::null_mut(),
            location_flags: 0,
            pose: XrPosef::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub create_flags: XrFlags64,
    pub usage_flags: XrFlags64,
    pub format: i64,
    pub sample_count: u32,
    pub width: u32,
    pub height: u32,
    pub face_count: u32,
    pub array_size: u32,
    pub mip_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainSubImage {
    pub swapchain: XrSwapchain,
    pub image_rect: XrRect2Di,
    pub image_array_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageBaseHeader {
    pub ty: XrStructureType,
    pub next: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageAcquireInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageWaitInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub timeout: XrDuration,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageReleaseInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrViewLocateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub view_configuration_type: XrViewConfigurationType,
    pub display_time: XrTime,
    pub space: XrSpace,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrViewState {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub view_state_flags: XrFlags64,
}

impl Default for XrViewState {
    fn default() -> Self {
        Self {
            ty: XrStructureType::VIEW_STATE,
            next: std::ptr::null_mut(),
            view_state_flags: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrView {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub pose: XrPosef,
    pub fov: XrFovf,
}

impl Default for XrView {
    fn default() -> Self {
        Self {
            ty: XrStructureType::VIEW,
            next: std::ptr::null_mut(),
            pose: XrPosef::default(),
            fov: XrFovf::default(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrFrameWaitInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrFrameState {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub predicted_display_time: XrTime,
    pub predicted_display_period: XrDuration,
    pub should_render: XrBool32,
}

impl Default for XrFrameState {
    fn default() -> Self {
        Self {
            ty: XrStructureType::FRAME_STATE,
            next: std::ptr::null_mut(),
            predicted_display_time: 0,
            predicted_display_period: 0,
            should_render: XR_FALSE,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrFrameBeginInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrCompositionLayerBaseHeader {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub layer_flags: XrFlags64,
    pub space: XrSpace,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrCompositionLayerProjectionView {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub pose: XrPosef,
    pub fov: XrFovf,
    pub sub_image: XrSwapchainSubImage,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrCompositionLayerProjection {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub layer_flags: XrFlags64,
    pub space: XrSpace,
    pub view_count: u32,
    pub views: *const XrCompositionLayerProjectionView,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrFrameEndInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub display_time: XrTime,
    pub environment_blend_mode: XrEnvironmentBlendMode,
    pub layer_count: u32,
    pub layers: *const *const XrCompositionLayerBaseHeader,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrEventDataBuffer {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub varying: [u8; 4000],
}

impl Default for XrEventDataBuffer {
    fn default() -> Self {
        Self {
            ty: XrStructureType::EVENT_DATA_BUFFER,
            next: std::ptr::null(),
            varying: [0; 4000],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrEventDataSessionStateChanged {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub session: XrSession,
    pub state: XrSessionState,
    pub time: XrTime,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionSetCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub action_set_name: [c_char; XR_MAX_ACTION_SET_NAME_SIZE],
    pub localized_action_set_name: [c_char; XR_MAX_LOCALIZED_ACTION_SET_NAME_SIZE],
    pub priority: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionCreateInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub action_name: [c_char; XR_MAX_ACTION_NAME_SIZE],
    pub action_type: XrActionType,
    pub count_subaction_paths: u32,
    pub subaction_paths: *const XrPath,
    pub localized_action_name: [c_char; XR_MAX_LOCALIZED_ACTION_NAME_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionSuggestedBinding {
    pub action: XrAction,
    pub binding: XrPath,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrInteractionProfileSuggestedBinding {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub interaction_profile: XrPath,
    pub count_suggested_bindings: u32,
    pub suggested_bindings: *const XrActionSuggestedBinding,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSessionActionSetsAttachInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub count_action_sets: u32,
    pub action_sets: *const XrActionSet,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActiveActionSet {
    pub action_set: XrActionSet,
    pub subaction_path: XrPath,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionsSyncInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub count_active_action_sets: u32,
    pub active_action_sets: *const XrActiveActionSet,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionStateGetInfo {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub action: XrAction,
    pub subaction_path: XrPath,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionStatePose {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub is_active: XrBool32,
}

impl Default for XrActionStatePose {
    fn default() -> Self {
        Self {
            ty: XrStructureType::ACTION_STATE_POSE,
            next: std::ptr::null_mut(),
            is_active: XR_FALSE,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionStateFloat {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub current_state: f32,
    pub changed_since_last_sync: XrBool32,
    pub last_change_time: XrTime,
    pub is_active: XrBool32,
}

impl Default for XrActionStateFloat {
    fn default() -> Self {
        Self {
            ty: XrStructureType::ACTION_STATE_FLOAT,
            next: std::ptr::null_mut(),
            current_state: 0.0,
            changed_since_last_sync: XR_FALSE,
            last_change_time: 0,
            is_active: XR_FALSE,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionStateVector2f {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub current_state: XrVector2f,
    pub changed_since_last_sync: XrBool32,
    pub last_change_time: XrTime,
    pub is_active: XrBool32,
}

impl Default for XrActionStateVector2f {
    fn default() -> Self {
        Self {
            ty: XrStructureType::ACTION_STATE_VECTOR2F,
            next: std::ptr::null_mut(),
            current_state: XrVector2f::default(),
            changed_since_last_sync: XR_FALSE,
            last_change_time: 0,
            is_active: XR_FALSE,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrActionStateBoolean {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub current_state: XrBool32,
    pub changed_since_last_sync: XrBool32,
    pub last_change_time: XrTime,
    pub is_active: XrBool32,
}

impl Default for XrActionStateBoolean {
    fn default() -> Self {
        Self {
            ty: XrStructureType::ACTION_STATE_BOOLEAN,
            next: std::ptr::null_mut(),
            current_state: XR_FALSE,
            changed_since_last_sync: XR_FALSE,
            last_change_time: 0,
            is_active: XR_FALSE,
        }
    }
}

// ---- Graphics Binding Structs (XR_KHR_D3D12_enable & XR_KHR_vulkan_enable) ----

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrLuid {
    pub low_part: u32,
    pub high_part: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrGraphicsRequirementsD3D12KHR {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub adapter_luid: XrLuid,
    pub min_feature_level: i32,
}

impl Default for XrGraphicsRequirementsD3D12KHR {
    fn default() -> Self {
        Self {
            ty: XrStructureType::GRAPHICS_REQUIREMENTS_D3D12_KHR,
            next: std::ptr::null_mut(),
            adapter_luid: XrLuid::default(),
            min_feature_level: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrGraphicsBindingD3D12KHR {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub device: *mut c_void,
    pub queue: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageD3D12KHR {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub texture: *mut c_void,
}

impl Default for XrSwapchainImageD3D12KHR {
    fn default() -> Self {
        Self {
            ty: XrStructureType::SWAPCHAIN_IMAGE_D3D12_KHR,
            next: std::ptr::null_mut(),
            texture: std::ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrGraphicsRequirementsVulkanKHR {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub min_api_version_supported: XrVersion,
    pub max_api_version_supported: XrVersion,
}

impl Default for XrGraphicsRequirementsVulkanKHR {
    fn default() -> Self {
        Self {
            ty: XrStructureType::GRAPHICS_REQUIREMENTS_VULKAN_KHR,
            next: std::ptr::null_mut(),
            min_api_version_supported: 0,
            max_api_version_supported: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrGraphicsBindingVulkanKHR {
    pub ty: XrStructureType,
    pub next: *const c_void,
    pub instance: *mut c_void,
    pub physical_device: *mut c_void,
    pub device: *mut c_void,
    pub queue_family_index: u32,
    pub queue_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XrSwapchainImageVulkanKHR {
    pub ty: XrStructureType,
    pub next: *mut c_void,
    pub image: u64,
}

impl Default for XrSwapchainImageVulkanKHR {
    fn default() -> Self {
        Self {
            ty: XrStructureType::SWAPCHAIN_IMAGE_VULKAN_KHR,
            next: std::ptr::null_mut(),
            image: 0,
        }
    }
}

// ---- C-ABI Function Pointer Types ----

pub type PfnXrVoidFunction = unsafe extern "system" fn();
pub type PfnXrGetInstanceProcAddr = unsafe extern "system" fn(
    instance: XrInstance,
    name: *const c_char,
    function: *mut Option<PfnXrVoidFunction>,
) -> XrResult;

pub type PfnXrEnumerateInstanceExtensionProperties = unsafe extern "system" fn(
    layer_name: *const c_char,
    property_capacity_input: u32,
    property_count_output: *mut u32,
    properties: *mut XrExtensionProperties,
) -> XrResult;
pub type PfnXrCreateInstance = unsafe extern "system" fn(
    create_info: *const XrInstanceCreateInfo,
    instance: *mut XrInstance,
) -> XrResult;
pub type PfnXrDestroyInstance = unsafe extern "system" fn(instance: XrInstance) -> XrResult;
pub type PfnXrGetSystem = unsafe extern "system" fn(
    instance: XrInstance,
    get_info: *const XrSystemGetInfo,
    system_id: *mut XrSystemId,
) -> XrResult;
pub type PfnXrGetSystemProperties = unsafe extern "system" fn(
    instance: XrInstance,
    system_id: XrSystemId,
    properties: *mut XrSystemProperties,
) -> XrResult;
pub type PfnXrEnumerateViewConfigurationViews = unsafe extern "system" fn(
    instance: XrInstance,
    system_id: XrSystemId,
    view_configuration_type: XrViewConfigurationType,
    view_capacity_input: u32,
    view_count_output: *mut u32,
    views: *mut XrViewConfigurationView,
) -> XrResult;
pub type PfnXrEnumerateSwapchainFormats = unsafe extern "system" fn(
    session: XrSession,
    format_capacity_input: u32,
    format_count_output: *mut u32,
    formats: *mut i64,
) -> XrResult;
pub type PfnXrCreateSession = unsafe extern "system" fn(
    instance: XrInstance,
    create_info: *const XrSessionCreateInfo,
    session: *mut XrSession,
) -> XrResult;
pub type PfnXrDestroySession = unsafe extern "system" fn(session: XrSession) -> XrResult;
pub type PfnXrBeginSession = unsafe extern "system" fn(
    session: XrSession,
    begin_info: *const XrSessionBeginInfo,
) -> XrResult;
pub type PfnXrEndSession = unsafe extern "system" fn(session: XrSession) -> XrResult;
pub type PfnXrPollEvent = unsafe extern "system" fn(
    instance: XrInstance,
    event_data: *mut XrEventDataBuffer,
) -> XrResult;
pub type PfnXrCreateReferenceSpace = unsafe extern "system" fn(
    session: XrSession,
    create_info: *const XrReferenceSpaceCreateInfo,
    space: *mut XrSpace,
) -> XrResult;
pub type PfnXrCreateActionSpace = unsafe extern "system" fn(
    session: XrSession,
    create_info: *const XrActionSpaceCreateInfo,
    space: *mut XrSpace,
) -> XrResult;
pub type PfnXrDestroySpace = unsafe extern "system" fn(space: XrSpace) -> XrResult;
pub type PfnXrCreateSwapchain = unsafe extern "system" fn(
    session: XrSession,
    create_info: *const XrSwapchainCreateInfo,
    swapchain: *mut XrSwapchain,
) -> XrResult;
pub type PfnXrDestroySwapchain = unsafe extern "system" fn(swapchain: XrSwapchain) -> XrResult;
pub type PfnXrEnumerateSwapchainImages = unsafe extern "system" fn(
    swapchain: XrSwapchain,
    image_capacity_input: u32,
    image_count_output: *mut u32,
    images: *mut XrSwapchainImageBaseHeader,
) -> XrResult;
pub type PfnXrAcquireSwapchainImage = unsafe extern "system" fn(
    swapchain: XrSwapchain,
    acquire_info: *const XrSwapchainImageAcquireInfo,
    index: *mut u32,
) -> XrResult;
pub type PfnXrWaitSwapchainImage = unsafe extern "system" fn(
    swapchain: XrSwapchain,
    wait_info: *const XrSwapchainImageWaitInfo,
) -> XrResult;
pub type PfnXrReleaseSwapchainImage = unsafe extern "system" fn(
    swapchain: XrSwapchain,
    release_info: *const XrSwapchainImageReleaseInfo,
) -> XrResult;
pub type PfnXrWaitFrame = unsafe extern "system" fn(
    session: XrSession,
    frame_wait_info: *const XrFrameWaitInfo,
    frame_state: *mut XrFrameState,
) -> XrResult;
pub type PfnXrBeginFrame = unsafe extern "system" fn(
    session: XrSession,
    frame_begin_info: *const XrFrameBeginInfo,
) -> XrResult;
pub type PfnXrEndFrame = unsafe extern "system" fn(
    session: XrSession,
    frame_end_info: *const XrFrameEndInfo,
) -> XrResult;
pub type PfnXrLocateViews = unsafe extern "system" fn(
    session: XrSession,
    view_locate_info: *const XrViewLocateInfo,
    view_state: *mut XrViewState,
    view_capacity_input: u32,
    view_count_output: *mut u32,
    views: *mut XrView,
) -> XrResult;
pub type PfnXrLocateSpace = unsafe extern "system" fn(
    space: XrSpace,
    base_space: XrSpace,
    time: XrTime,
    location: *mut XrSpaceLocation,
) -> XrResult;
pub type PfnXrCreateActionSet = unsafe extern "system" fn(
    instance: XrInstance,
    create_info: *const XrActionSetCreateInfo,
    action_set: *mut XrActionSet,
) -> XrResult;
pub type PfnXrDestroyActionSet = unsafe extern "system" fn(action_set: XrActionSet) -> XrResult;
pub type PfnXrCreateAction = unsafe extern "system" fn(
    action_set: XrActionSet,
    create_info: *const XrActionCreateInfo,
    action: *mut XrAction,
) -> XrResult;
pub type PfnXrDestroyAction = unsafe extern "system" fn(action: XrAction) -> XrResult;
pub type PfnXrStringToPath = unsafe extern "system" fn(
    instance: XrInstance,
    path_string: *const c_char,
    path: *mut XrPath,
) -> XrResult;
pub type PfnXrSuggestInteractionProfileBindings = unsafe extern "system" fn(
    instance: XrInstance,
    suggested_bindings: *const XrInteractionProfileSuggestedBinding,
) -> XrResult;
pub type PfnXrAttachSessionActionSets = unsafe extern "system" fn(
    session: XrSession,
    attach_info: *const XrSessionActionSetsAttachInfo,
) -> XrResult;
pub type PfnXrSyncActions = unsafe extern "system" fn(
    session: XrSession,
    sync_info: *const XrActionsSyncInfo,
) -> XrResult;
pub type PfnXrGetActionStatePose = unsafe extern "system" fn(
    session: XrSession,
    get_info: *const XrActionStateGetInfo,
    state: *mut XrActionStatePose,
) -> XrResult;
pub type PfnXrGetActionStateFloat = unsafe extern "system" fn(
    session: XrSession,
    get_info: *const XrActionStateGetInfo,
    state: *mut XrActionStateFloat,
) -> XrResult;
pub type PfnXrGetActionStateBoolean = unsafe extern "system" fn(
    session: XrSession,
    get_info: *const XrActionStateGetInfo,
    state: *mut XrActionStateBoolean,
) -> XrResult;
pub type PfnXrGetActionStateVector2f = unsafe extern "system" fn(
    session: XrSession,
    get_info: *const XrActionStateGetInfo,
    state: *mut XrActionStateVector2f,
) -> XrResult;
pub type PfnXrGetD3D12GraphicsRequirementsKHR = unsafe extern "system" fn(
    instance: XrInstance,
    system_id: XrSystemId,
    graphics_requirements: *mut XrGraphicsRequirementsD3D12KHR,
) -> XrResult;
pub type PfnXrGetVulkanGraphicsRequirementsKHR = unsafe extern "system" fn(
    instance: XrInstance,
    system_id: XrSystemId,
    graphics_requirements: *mut XrGraphicsRequirementsVulkanKHR,
) -> XrResult;

// ============================================================================
// Dynamic Windows `openxr_loader.dll` Loader & Dispatch Table
// ============================================================================

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn LoadLibraryExW(lp_lib_file_name: *const u16, h_file: *mut c_void, dw_flags: u32)
        -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    fn FreeLibrary(h_module: *mut c_void) -> i32;
    fn GetLastError() -> u32;
}

#[cfg(windows)]
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;

/// RAII wrapper around a dynamically loaded `openxr_loader.dll` module handle.
pub struct OpenXrLibrary {
    #[cfg(windows)]
    module: *mut c_void,
    pub path: String,
    pub get_instance_proc_addr: PfnXrGetInstanceProcAddr,
}

#[cfg(windows)]
unsafe impl Send for OpenXrLibrary {}
#[cfg(windows)]
unsafe impl Sync for OpenXrLibrary {}

impl Drop for OpenXrLibrary {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.module.is_null() {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
            self.module = std::ptr::null_mut();
        }
    }
}

impl OpenXrLibrary {
    /// Dynamically load `openxr_loader.dll` (zero link-time SDK dependency) and resolve `xrGetInstanceProcAddr`.
    pub fn load() -> Result<Self, String> {
        #[cfg(not(windows))]
        {
            Err("Dynamic openxr_loader.dll loading is only supported on Windows targets".to_string())
        }
        #[cfg(windows)]
        {
            let mut candidates: Vec<(PathBuf, bool)> = candidate_loader_paths()
                .into_iter()
                .map(|p| (p, true))
                .collect();
            candidates.push((PathBuf::from("openxr_loader.dll"), false));

            let mut last_err = 0u32;
            for (path, is_explicit) in candidates {
                let wide: Vec<u16> = path
                    .as_os_str()
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let module = unsafe {
                    if is_explicit && path.is_absolute() {
                        LoadLibraryExW(
                            wide.as_ptr(),
                            std::ptr::null_mut(),
                            LOAD_WITH_ALTERED_SEARCH_PATH,
                        )
                    } else {
                        LoadLibraryW(wide.as_ptr())
                    }
                };
                if module.is_null() {
                    last_err = unsafe { GetLastError() };
                    continue;
                }
                let sym = unsafe { GetProcAddress(module, c"xrGetInstanceProcAddr".as_ptr()) };
                if sym.is_null() {
                    last_err = unsafe { GetLastError() };
                    unsafe {
                        let _ = FreeLibrary(module);
                    }
                    continue;
                }
                // SAFETY: `sym` was resolved by `GetProcAddress(..., "xrGetInstanceProcAddr")`
                // from `openxr_loader.dll`, which exports the Khronos C-ABI `xrGetInstanceProcAddr`.
                let get_instance_proc_addr: PfnXrGetInstanceProcAddr =
                    unsafe { std::mem::transmute::<*mut c_void, PfnXrGetInstanceProcAddr>(sym) };
                return Ok(Self {
                    module,
                    path: path.display().to_string(),
                    get_instance_proc_addr,
                });
            }
            Err(format!(
                "openxr_loader.dll unavailable (Win32 GetLastError={last_err})"
            ))
        }
    }
}

unsafe fn resolve_xr_fn<T: Copy>(
    get_proc: PfnXrGetInstanceProcAddr,
    instance: XrInstance,
    name: &CStr,
) -> Result<T, String> {
    let mut pfn: Option<PfnXrVoidFunction> = None;
    let res = unsafe { get_proc(instance, name.as_ptr(), &mut pfn) };
    if res != XrResult::SUCCESS {
        return Err(format!(
            "xrGetInstanceProcAddr({}) failed with {:?}",
            name.to_string_lossy(),
            res
        ));
    }
    let Some(func) = pfn else {
        return Err(format!(
            "xrGetInstanceProcAddr({}) returned null function pointer",
            name.to_string_lossy()
        ));
    };
    if std::mem::size_of::<T>() != std::mem::size_of::<PfnXrVoidFunction>() {
        return Err("OpenXR function pointer size mismatch".to_string());
    }
    // SAFETY: Caller supplies the exact Khronos `extern "system" fn` type matching `name`.
    Ok(unsafe { std::mem::transmute_copy(&func) })
}

/// Complete OpenXR 1.0/1.1 C-ABI dispatch table resolved via `xrGetInstanceProcAddr`.
#[derive(Clone, Copy)]
pub struct OpenXrDispatchTable {
    pub get_instance_proc_addr: PfnXrGetInstanceProcAddr,
    pub enumerate_instance_extension_properties: PfnXrEnumerateInstanceExtensionProperties,
    pub create_instance: PfnXrCreateInstance,
    pub destroy_instance: Option<PfnXrDestroyInstance>,
    pub get_system: Option<PfnXrGetSystem>,
    pub get_system_properties: Option<PfnXrGetSystemProperties>,
    pub enumerate_view_configuration_views: Option<PfnXrEnumerateViewConfigurationViews>,
    pub enumerate_swapchain_formats: Option<PfnXrEnumerateSwapchainFormats>,
    pub create_session: Option<PfnXrCreateSession>,
    pub destroy_session: Option<PfnXrDestroySession>,
    pub begin_session: Option<PfnXrBeginSession>,
    pub end_session: Option<PfnXrEndSession>,
    pub poll_event: Option<PfnXrPollEvent>,
    pub create_reference_space: Option<PfnXrCreateReferenceSpace>,
    pub create_action_space: Option<PfnXrCreateActionSpace>,
    pub destroy_space: Option<PfnXrDestroySpace>,
    pub create_swapchain: Option<PfnXrCreateSwapchain>,
    pub destroy_swapchain: Option<PfnXrDestroySwapchain>,
    pub enumerate_swapchain_images: Option<PfnXrEnumerateSwapchainImages>,
    pub acquire_swapchain_image: Option<PfnXrAcquireSwapchainImage>,
    pub wait_swapchain_image: Option<PfnXrWaitSwapchainImage>,
    pub release_swapchain_image: Option<PfnXrReleaseSwapchainImage>,
    pub wait_frame: Option<PfnXrWaitFrame>,
    pub begin_frame: Option<PfnXrBeginFrame>,
    pub end_frame: Option<PfnXrEndFrame>,
    pub locate_views: Option<PfnXrLocateViews>,
    pub locate_space: Option<PfnXrLocateSpace>,
    pub create_action_set: Option<PfnXrCreateActionSet>,
    pub destroy_action_set: Option<PfnXrDestroyActionSet>,
    pub create_action: Option<PfnXrCreateAction>,
    pub destroy_action: Option<PfnXrDestroyAction>,
    pub string_to_path: Option<PfnXrStringToPath>,
    pub suggest_interaction_profile_bindings: Option<PfnXrSuggestInteractionProfileBindings>,
    pub attach_session_action_sets: Option<PfnXrAttachSessionActionSets>,
    pub sync_actions: Option<PfnXrSyncActions>,
    pub get_action_state_pose: Option<PfnXrGetActionStatePose>,
    pub get_action_state_float: Option<PfnXrGetActionStateFloat>,
    pub get_action_state_boolean: Option<PfnXrGetActionStateBoolean>,
    pub get_action_state_vector2f: Option<PfnXrGetActionStateVector2f>,
    pub get_d3d12_graphics_requirements_khr: Option<PfnXrGetD3D12GraphicsRequirementsKHR>,
    pub get_vulkan_graphics_requirements_khr: Option<PfnXrGetVulkanGraphicsRequirementsKHR>,
}

impl OpenXrDispatchTable {
    /// Resolve pre-instance functions (`xrEnumerateInstanceExtensionProperties`, `xrCreateInstance`).
    pub fn load_pre_instance(get_proc: PfnXrGetInstanceProcAddr) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                get_instance_proc_addr: get_proc,
                enumerate_instance_extension_properties: resolve_xr_fn(
                    get_proc,
                    XrInstance::NULL,
                    c"xrEnumerateInstanceExtensionProperties",
                )?,
                create_instance: resolve_xr_fn(
                    get_proc,
                    XrInstance::NULL,
                    c"xrCreateInstance",
                )?,
                destroy_instance: None,
                get_system: None,
                get_system_properties: None,
                enumerate_view_configuration_views: None,
                enumerate_swapchain_formats: None,
                create_session: None,
                destroy_session: None,
                begin_session: None,
                end_session: None,
                poll_event: None,
                create_reference_space: None,
                create_action_space: None,
                destroy_space: None,
                create_swapchain: None,
                destroy_swapchain: None,
                enumerate_swapchain_images: None,
                acquire_swapchain_image: None,
                wait_swapchain_image: None,
                release_swapchain_image: None,
                wait_frame: None,
                begin_frame: None,
                end_frame: None,
                locate_views: None,
                locate_space: None,
                create_action_set: None,
                destroy_action_set: None,
                create_action: None,
                destroy_action: None,
                string_to_path: None,
                suggest_interaction_profile_bindings: None,
                attach_session_action_sets: None,
                sync_actions: None,
                get_action_state_pose: None,
                get_action_state_float: None,
                get_action_state_boolean: None,
                get_action_state_vector2f: None,
                get_d3d12_graphics_requirements_khr: None,
                get_vulkan_graphics_requirements_khr: None,
            })
        }
    }

    /// Populate all instance, session, swapchain, frame, and action function pointers for `instance`.
    pub fn load_instance(&mut self, instance: XrInstance) -> Result<(), String> {
        let gp = self.get_instance_proc_addr;
        unsafe {
            self.destroy_instance = Some(resolve_xr_fn(gp, instance, c"xrDestroyInstance")?);
            self.get_system = Some(resolve_xr_fn(gp, instance, c"xrGetSystem")?);
            self.get_system_properties =
                Some(resolve_xr_fn(gp, instance, c"xrGetSystemProperties")?);
            self.enumerate_view_configuration_views = Some(resolve_xr_fn(
                gp,
                instance,
                c"xrEnumerateViewConfigurationViews",
            )?);
            self.enumerate_swapchain_formats =
                Some(resolve_xr_fn(gp, instance, c"xrEnumerateSwapchainFormats")?);
            self.create_session = Some(resolve_xr_fn(gp, instance, c"xrCreateSession")?);
            self.destroy_session = Some(resolve_xr_fn(gp, instance, c"xrDestroySession")?);
            self.begin_session = Some(resolve_xr_fn(gp, instance, c"xrBeginSession")?);
            self.end_session = Some(resolve_xr_fn(gp, instance, c"xrEndSession")?);
            self.poll_event = Some(resolve_xr_fn(gp, instance, c"xrPollEvent")?);
            self.create_reference_space =
                Some(resolve_xr_fn(gp, instance, c"xrCreateReferenceSpace")?);
            self.create_action_space =
                Some(resolve_xr_fn(gp, instance, c"xrCreateActionSpace")?);
            self.destroy_space = Some(resolve_xr_fn(gp, instance, c"xrDestroySpace")?);
            self.create_swapchain = Some(resolve_xr_fn(gp, instance, c"xrCreateSwapchain")?);
            self.destroy_swapchain = Some(resolve_xr_fn(gp, instance, c"xrDestroySwapchain")?);
            self.enumerate_swapchain_images =
                Some(resolve_xr_fn(gp, instance, c"xrEnumerateSwapchainImages")?);
            self.acquire_swapchain_image =
                Some(resolve_xr_fn(gp, instance, c"xrAcquireSwapchainImage")?);
            self.wait_swapchain_image =
                Some(resolve_xr_fn(gp, instance, c"xrWaitSwapchainImage")?);
            self.release_swapchain_image =
                Some(resolve_xr_fn(gp, instance, c"xrReleaseSwapchainImage")?);
            self.wait_frame = Some(resolve_xr_fn(gp, instance, c"xrWaitFrame")?);
            self.begin_frame = Some(resolve_xr_fn(gp, instance, c"xrBeginFrame")?);
            self.end_frame = Some(resolve_xr_fn(gp, instance, c"xrEndFrame")?);
            self.locate_views = Some(resolve_xr_fn(gp, instance, c"xrLocateViews")?);
            self.locate_space = Some(resolve_xr_fn(gp, instance, c"xrLocateSpace")?);
            self.create_action_set = Some(resolve_xr_fn(gp, instance, c"xrCreateActionSet")?);
            self.destroy_action_set = Some(resolve_xr_fn(gp, instance, c"xrDestroyActionSet")?);
            self.create_action = Some(resolve_xr_fn(gp, instance, c"xrCreateAction")?);
            self.destroy_action = Some(resolve_xr_fn(gp, instance, c"xrDestroyAction")?);
            self.string_to_path = Some(resolve_xr_fn(gp, instance, c"xrStringToPath")?);
            self.suggest_interaction_profile_bindings = Some(resolve_xr_fn(
                gp,
                instance,
                c"xrSuggestInteractionProfileBindings",
            )?);
            self.attach_session_action_sets =
                Some(resolve_xr_fn(gp, instance, c"xrAttachSessionActionSets")?);
            self.sync_actions = Some(resolve_xr_fn(gp, instance, c"xrSyncActions")?);
            self.get_action_state_pose =
                Some(resolve_xr_fn(gp, instance, c"xrGetActionStatePose")?);
            self.get_action_state_float =
                Some(resolve_xr_fn(gp, instance, c"xrGetActionStateFloat")?);
            self.get_action_state_boolean =
                Some(resolve_xr_fn(gp, instance, c"xrGetActionStateBoolean")?);
            self.get_action_state_vector2f =
                resolve_xr_fn(gp, instance, c"xrGetActionStateVector2f").ok();
            self.get_d3d12_graphics_requirements_khr =
                resolve_xr_fn(gp, instance, c"xrGetD3D12GraphicsRequirementsKHR").ok();
            self.get_vulkan_graphics_requirements_khr =
                resolve_xr_fn(gp, instance, c"xrGetVulkanGraphicsRequirementsKHR").ok();
        }
        Ok(())
    }
}

// ============================================================================
// High-Level OpenXR Session, Stereo Views, Tracked Hands/Controllers & Fallback
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenXrSessionMode {
    /// Connected to a live OS OpenXR runtime via `openxr_loader.dll` C-ABI FFI.
    LiveRuntime,
    /// Graceful deterministic desktop/CI fallback when no OpenXR runtime or HMD is installed.
    HeadlessMock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenXrGraphicsApi {
    D3D12,
    Vulkan,
    Mock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenXrHandPose {
    pub pose_valid: bool,
    pub position: [f32; 3],
    pub orientation: [f32; 4],
    pub trigger: f32,
    pub grip: f32,
    pub thumbstick: [f32; 2],
    pub primary_button: bool,
    pub secondary_button: bool,
}

impl Default for OpenXrHandPose {
    fn default() -> Self {
        Self {
            pose_valid: false,
            position: [0.0, 1.0, -0.35],
            orientation: [0.0, 0.0, 0.0, 1.0],
            trigger: 0.0,
            grip: 0.0,
            thumbstick: [0.0, 0.0],
            primary_button: false,
            secondary_button: false,
        }
    }
}

/// Tracked VR hands/controllers and eye-gaze telemetry for the current OpenXR frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OpenXrHandControllerState {
    pub left: OpenXrHandPose,
    pub right: OpenXrHandPose,
    pub eye_gaze_valid: bool,
    pub left_fovea_uv: [f32; 2],
    pub right_fovea_uv: [f32; 2],
}

/// Predicted per-eye poses, asymmetric off-axis FOVs, and view-projection matrices for a VR frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenXrFrameViews {
    pub predicted_display_time_ns: i64,
    pub should_render: bool,
    pub left_pose: XrPosef,
    pub right_pose: XrPosef,
    pub left_fov: XrFovf,
    pub right_fov: XrFovf,
    pub left_view_proj: Mat4,
    pub right_view_proj: Mat4,
    pub left_eye_pos: [f32; 3],
    pub right_eye_pos: [f32; 3],
    pub atw_delta_mat: [[f32; 4]; 4],
    pub left_fovea_uv: [f32; 2],
    pub right_fovea_uv: [f32; 2],
}

/// Result returned by [`crate::Renderer::render_openxr_stereo_frame`].
#[derive(Clone, Debug)]
pub struct OpenXrStereoFrameResult {
    pub mode: OpenXrSessionMode,
    pub output_mode: VrOutputMode,
    pub views: OpenXrFrameViews,
    pub hands: OpenXrHandControllerState,
    pub stereo_width: u32,
    pub stereo_height: u32,
    pub composited_rgba: Vec<u8>,
    pub submitted_to_runtime: bool,
    pub frame_index: u64,
}

#[derive(Clone, Copy)]
enum OpenXrSwapchainImage {
    #[cfg(windows)]
    D3D12(*mut c_void),
    Vulkan(u64),
}

// SAFETY: Swapchain image handles (`ID3D12Resource*` owned by OpenXR swapchain / `VkImage` u64)
// are thread-safe API handles synchronized by OpenXR `xrAcquireSwapchainImage`/`xrWaitSwapchainImage`.
unsafe impl Send for OpenXrSwapchainImage {}
unsafe impl Sync for OpenXrSwapchainImage {}

/// Active live OpenXR C-ABI session + swapchains + action bindings with deterministic RAII cleanup.
pub struct OpenXrLiveRuntime {
    _library: OpenXrLibrary,
    dispatch: OpenXrDispatchTable,
    instance: XrInstance,
    system_id: XrSystemId,
    system_name: String,
    session: XrSession,
    app_space: XrSpace,
    view_space: XrSpace,
    swapchains: [XrSwapchain; 2],
    swapchain_images: [Vec<OpenXrSwapchainImage>; 2],
    action_set: XrActionSet,
    hand_pose_action: XrAction,
    trigger_action: XrAction,
    grip_action: XrAction,
    thumbstick_action: XrAction,
    primary_btn_action: XrAction,
    secondary_btn_action: XrAction,
    hand_paths: [XrPath; 2],
    hand_spaces: [XrSpace; 2],
    session_state: XrSessionState,
    session_running: bool,
    graphics_api: OpenXrGraphicsApi,
    eye_width: u32,
    eye_height: u32,
    swapchain_format: i64,
    wgpu_format: wgpu::TextureFormat,
}

impl Drop for OpenXrLiveRuntime {
    fn drop(&mut self) {
        unsafe {
            if let Some(end_session) = self.dispatch.end_session {
                if self.session != XrSession::NULL && self.session_running {
                    let _ = end_session(self.session);
                }
            }
            if let Some(destroy_space) = self.dispatch.destroy_space {
                for s in self.hand_spaces {
                    if s != XrSpace::NULL {
                        let _ = destroy_space(s);
                    }
                }
                if self.view_space != XrSpace::NULL {
                    let _ = destroy_space(self.view_space);
                }
                if self.app_space != XrSpace::NULL {
                    let _ = destroy_space(self.app_space);
                }
            }
            if let Some(destroy_action) = self.dispatch.destroy_action {
                for a in [
                    self.hand_pose_action,
                    self.trigger_action,
                    self.grip_action,
                    self.thumbstick_action,
                    self.primary_btn_action,
                    self.secondary_btn_action,
                ] {
                    if a != XrAction::NULL {
                        let _ = destroy_action(a);
                    }
                }
            }
            if let Some(destroy_action_set) = self.dispatch.destroy_action_set {
                if self.action_set != XrActionSet::NULL {
                    let _ = destroy_action_set(self.action_set);
                }
            }
            if let Some(destroy_sc) = self.dispatch.destroy_swapchain {
                for sc in self.swapchains {
                    if sc != XrSwapchain::NULL {
                        let _ = destroy_sc(sc);
                    }
                }
            }
            if let Some(destroy_session) = self.dispatch.destroy_session {
                if self.session != XrSession::NULL {
                    let _ = destroy_session(self.session);
                }
            }
            if let Some(destroy_instance) = self.dispatch.destroy_instance {
                if self.instance != XrInstance::NULL {
                    let _ = destroy_instance(self.instance);
                }
            }
        }
    }
}

fn write_cstr_buf<const N: usize>(dst: &mut [c_char; N], src: &str) {
    dst.fill(0);
    let bytes = src.as_bytes();
    let len = bytes.len().min(N.saturating_sub(1));
    for (d, &b) in dst.iter_mut().zip(&bytes[..len]) {
        *d = b as c_char;
    }
}

fn read_cstr_buf(src: &[c_char]) -> String {
    let bytes: Vec<u8> = src
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn xr_fov_projection(fov: XrFovf, znear: f32, zfar: f32) -> Mat4 {
    let l = fov.angle_left.tan();
    let r = fov.angle_right.tan();
    let u = fov.angle_up.tan();
    let d = fov.angle_down.tan();
    let w = (r - l).max(1e-4);
    let h = (u - d).max(1e-4);
    let range = (zfar - znear).max(1e-4);
    Mat4::from_cols_array(&[
        2.0 / w,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / h,
        0.0,
        0.0,
        (r + l) / w,
        (u + d) / h,
        -zfar / range,
        -1.0,
        0.0,
        0.0,
        -(zfar * znear) / range,
        0.0,
    ])
}

pub fn xr_pose_to_view_matrix(pose: XrPosef) -> Mat4 {
    let q = Quat::from_xyzw(
        pose.orientation.x,
        pose.orientation.y,
        pose.orientation.z,
        pose.orientation.w,
    )
    .normalize();
    let pos = Vec3::new(pose.position.x, pose.position.y, pose.position.z);
    Mat4::from_rotation_translation(q, pos).inverse()
}

impl OpenXrLiveRuntime {
    fn connect(
        device: &wgpu::Device,
        eye_width_hint: u32,
        eye_height_hint: u32,
    ) -> Result<Self, (String, Option<XrResult>)> {
        let library = OpenXrLibrary::load().map_err(|e| (e, None))?;
        let mut dispatch = OpenXrDispatchTable::load_pre_instance(library.get_instance_proc_addr)
            .map_err(|e| (e, None))?;

        // Enumerate instance extensions to pick graphics binding (`XR_KHR_D3D12_enable` / `XR_KHR_vulkan_enable`).
        let mut ext_count = 0u32;
        let res = unsafe {
            (dispatch.enumerate_instance_extension_properties)(
                std::ptr::null(),
                0,
                &mut ext_count,
                std::ptr::null_mut(),
            )
        };
        if !res.is_ok() {
            return Err((
                format!("xrEnumerateInstanceExtensionProperties count failed: {res:?}"),
                Some(res),
            ));
        }
        let mut exts = vec![XrExtensionProperties::default(); ext_count as usize];
        if ext_count > 0 {
            let res = unsafe {
                (dispatch.enumerate_instance_extension_properties)(
                    std::ptr::null(),
                    ext_count,
                    &mut ext_count,
                    exts.as_mut_ptr(),
                )
            };
            if !res.is_ok() {
                return Err((
                    format!("xrEnumerateInstanceExtensionProperties list failed: {res:?}"),
                    Some(res),
                ));
            }
        }
        let has_ext = |target: &str| {
            exts.iter()
                .any(|p| read_cstr_buf(&p.extension_name) == target)
        };

        #[cfg(windows)]
        let is_dx12 = unsafe { device.as_hal::<wgpu::hal::api::Dx12>().is_some() };
        #[cfg(not(windows))]
        let is_dx12 = false;
        let is_vulkan = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>().is_some() };
        let (graphics_api, gfx_ext) = if is_dx12 && has_ext("XR_KHR_D3D12_enable") {
            (OpenXrGraphicsApi::D3D12, c"XR_KHR_D3D12_enable".as_ptr())
        } else if is_vulkan && has_ext("XR_KHR_vulkan_enable") {
            (OpenXrGraphicsApi::Vulkan, c"XR_KHR_vulkan_enable".as_ptr())
        } else {
            return Err((
                "OpenXR runtime missing required graphics extension (XR_KHR_D3D12_enable / XR_KHR_vulkan_enable)".to_string(),
                Some(XrResult::ERROR_EXTENSION_NOT_PRESENT),
            ));
        };

        let mut app_info = XrApplicationInfo {
            application_name: [0; XR_MAX_APPLICATION_NAME_SIZE],
            application_version: 1,
            engine_name: [0; XR_MAX_ENGINE_NAME_SIZE],
            engine_version: 1,
            api_version: XR_API_VERSION_1_1,
        };
        write_cstr_buf(&mut app_info.application_name, "AetherEngine");
        write_cstr_buf(&mut app_info.engine_name, "AetherEngine");

        let ext_ptrs = [gfx_ext];
        let mut ici = XrInstanceCreateInfo {
            ty: XrStructureType::INSTANCE_CREATE_INFO,
            next: std::ptr::null(),
            create_flags: 0,
            application_info: app_info,
            enabled_api_layer_count: 0,
            enabled_api_layer_names: std::ptr::null(),
            enabled_extension_count: ext_ptrs.len() as u32,
            enabled_extension_names: ext_ptrs.as_ptr(),
        };

        let mut instance = XrInstance::NULL;
        let mut create_res = unsafe { (dispatch.create_instance)(&ici, &mut instance) };
        if create_res == XrResult::ERROR_API_VERSION_UNSUPPORTED {
            ici.application_info.api_version = XR_API_VERSION_1_0;
            create_res = unsafe { (dispatch.create_instance)(&ici, &mut instance) };
        }
        if create_res != XrResult::SUCCESS || instance == XrInstance::NULL {
            return Err((
                format!("xrCreateInstance failed: {create_res:?}"),
                Some(create_res),
            ));
        }

        if let Err(e) = dispatch.load_instance(instance) {
            if let Some(di) = dispatch.destroy_instance {
                unsafe {
                    let _ = di(instance);
                }
            }
            return Err((e, None));
        }

        // Get HMD SystemId
        let get_sys = dispatch.get_system.unwrap();
        let sys_info = XrSystemGetInfo {
            ty: XrStructureType::SYSTEM_GET_INFO,
            next: std::ptr::null(),
            form_factor: XrFormFactor::HeadMountedDisplay,
        };
        let mut system_id = XrSystemId::NULL;
        let res = unsafe { get_sys(instance, &sys_info, &mut system_id) };
        if res != XrResult::SUCCESS || system_id == XrSystemId::NULL {
            if let Some(di) = dispatch.destroy_instance {
                unsafe {
                    let _ = di(instance);
                }
            }
            return Err((format!("xrGetSystem failed: {res:?}"), Some(res)));
        }

        let mut sys_props = XrSystemProperties::default();
        if let Some(gsp) = dispatch.get_system_properties {
            let _ = unsafe { gsp(instance, system_id, &mut sys_props) };
        }
        let system_name = read_cstr_buf(&sys_props.system_name);

        // Mandatory OpenXR graphics requirements query before xrCreateSession
        match graphics_api {
            OpenXrGraphicsApi::D3D12 => {
                if let Some(req_fn) = dispatch.get_d3d12_graphics_requirements_khr {
                    let mut req = XrGraphicsRequirementsD3D12KHR::default();
                    let r = unsafe { req_fn(instance, system_id, &mut req) };
                    if r != XrResult::SUCCESS {
                        if let Some(di) = dispatch.destroy_instance {
                            unsafe {
                                let _ = di(instance);
                            }
                        }
                        return Err((
                            format!("xrGetD3D12GraphicsRequirementsKHR failed: {r:?}"),
                            Some(r),
                        ));
                    }
                }
            }
            OpenXrGraphicsApi::Vulkan => {
                if let Some(req_fn) = dispatch.get_vulkan_graphics_requirements_khr {
                    let mut req = XrGraphicsRequirementsVulkanKHR::default();
                    let r = unsafe { req_fn(instance, system_id, &mut req) };
                    if r != XrResult::SUCCESS {
                        if let Some(di) = dispatch.destroy_instance {
                            unsafe {
                                let _ = di(instance);
                            }
                        }
                        return Err((
                            format!("xrGetVulkanGraphicsRequirementsKHR failed: {r:?}"),
                            Some(r),
                        ));
                    }
                }
            }
            OpenXrGraphicsApi::Mock => {}
        }

        // View configuration views
        let enum_views = dispatch.enumerate_view_configuration_views.unwrap();
        let mut view_count = 0u32;
        let _ = unsafe {
            enum_views(
                instance,
                system_id,
                XrViewConfigurationType::PrimaryStereo,
                0,
                &mut view_count,
                std::ptr::null_mut(),
            )
        };
        let mut views = vec![XrViewConfigurationView::default(); view_count.max(2) as usize];
        if view_count >= 2 {
            let _ = unsafe {
                enum_views(
                    instance,
                    system_id,
                    XrViewConfigurationType::PrimaryStereo,
                    view_count,
                    &mut view_count,
                    views.as_mut_ptr(),
                )
            };
        }
        let eye_width = views[0].recommended_image_rect_width.max(eye_width_hint).max(64);
        let eye_height = views[0]
            .recommended_image_rect_height
            .max(eye_height_hint)
            .max(64);

        // Create OpenXR Session bound to native wgpu::hal D3D12 or Vulkan handles
        let mut session = XrSession::NULL;
        let create_sess = dispatch.create_session.unwrap();
        let sess_res = match graphics_api {
            OpenXrGraphicsApi::D3D12 => {
                #[cfg(windows)]
                {
                    use windows_core::Interface;
                    let hal_res = unsafe {
                        device.as_hal::<wgpu::hal::api::Dx12>().map(|d| {
                            (
                                d.raw_device().as_raw(),
                                d.raw_queue().as_raw(),
                            )
                        })
                    };
                    let Some((raw_dev, raw_queue)) = hal_res else {
                        if let Some(di) = dispatch.destroy_instance {
                            unsafe {
                                let _ = di(instance);
                            }
                        }
                        return Err(("wgpu DX12 HAL handles unavailable".to_string(), None));
                    };
                    let binding = XrGraphicsBindingD3D12KHR {
                        ty: XrStructureType::GRAPHICS_BINDING_D3D12_KHR,
                        next: std::ptr::null(),
                        device: raw_dev,
                        queue: raw_queue,
                    };
                    let sci = XrSessionCreateInfo {
                        ty: XrStructureType::SESSION_CREATE_INFO,
                        next: &binding as *const _ as *const c_void,
                        create_flags: 0,
                        system_id,
                    };
                    unsafe { create_sess(instance, &sci, &mut session) }
                }
                #[cfg(not(windows))]
                {
                    XrResult::ERROR_EXTENSION_NOT_PRESENT
                }
            }
            OpenXrGraphicsApi::Vulkan => {
                use ash::vk::Handle;
                let hal_res = unsafe {
                    device.as_hal::<wgpu::hal::api::Vulkan>().map(|d| {
                        (
                            d.shared_instance().raw_instance().handle().as_raw() as *mut c_void,
                            d.raw_physical_device().as_raw() as *mut c_void,
                            d.raw_device().handle().as_raw() as *mut c_void,
                            d.queue_family_index(),
                            d.queue_index(),
                        )
                    })
                };
                let Some((vk_inst, vk_phys, vk_dev, qfi, qi)) = hal_res else {
                    if let Some(di) = dispatch.destroy_instance {
                        unsafe {
                            let _ = di(instance);
                        }
                    }
                    return Err(("wgpu Vulkan HAL handles unavailable".to_string(), None));
                };
                let binding = XrGraphicsBindingVulkanKHR {
                    ty: XrStructureType::GRAPHICS_BINDING_VULKAN_KHR,
                    next: std::ptr::null(),
                    instance: vk_inst,
                    physical_device: vk_phys,
                    device: vk_dev,
                    queue_family_index: qfi,
                    queue_index: qi,
                };
                let sci = XrSessionCreateInfo {
                    ty: XrStructureType::SESSION_CREATE_INFO,
                    next: &binding as *const _ as *const c_void,
                    create_flags: 0,
                    system_id,
                };
                unsafe { create_sess(instance, &sci, &mut session) }
            }
            OpenXrGraphicsApi::Mock => XrResult::ERROR_RUNTIME_UNAVAILABLE,
        };

        if sess_res != XrResult::SUCCESS || session == XrSession::NULL {
            if let Some(di) = dispatch.destroy_instance {
                unsafe {
                    let _ = di(instance);
                }
            }
            return Err((
                format!("xrCreateSession failed: {sess_res:?}"),
                Some(sess_res),
            ));
        }

        let mut rt = Self {
            _library: library,
            dispatch,
            instance,
            system_id,
            system_name,
            session,
            app_space: XrSpace::NULL,
            view_space: XrSpace::NULL,
            swapchains: [XrSwapchain::NULL; 2],
            swapchain_images: [Vec::new(), Vec::new()],
            action_set: XrActionSet::NULL,
            hand_pose_action: XrAction::NULL,
            trigger_action: XrAction::NULL,
            grip_action: XrAction::NULL,
            thumbstick_action: XrAction::NULL,
            primary_btn_action: XrAction::NULL,
            secondary_btn_action: XrAction::NULL,
            hand_paths: [XrPath::NULL; 2],
            hand_spaces: [XrSpace::NULL; 2],
            session_state: XrSessionState::IDLE,
            session_running: false,
            graphics_api,
            eye_width,
            eye_height,
            swapchain_format: 0,
            wgpu_format: wgpu::TextureFormat::Rgba8UnormSrgb,
        };

        rt.init_spaces_swapchains_actions()
            .map_err(|e| (e, None))?;
        Ok(rt)
    }

    fn init_spaces_swapchains_actions(&mut self) -> Result<(), String> {
        let create_ref_space = self.dispatch.create_reference_space.unwrap();
        let local_ci = XrReferenceSpaceCreateInfo {
            ty: XrStructureType::REFERENCE_SPACE_CREATE_INFO,
            next: std::ptr::null(),
            reference_space_type: XrReferenceSpaceType::Local,
            pose_in_reference_space: XrPosef::default(),
        };
        let r = unsafe { create_ref_space(self.session, &local_ci, &mut self.app_space) };
        if r != XrResult::SUCCESS {
            return Err(format!("xrCreateReferenceSpace(LOCAL) failed: {r:?}"));
        }
        let view_ci = XrReferenceSpaceCreateInfo {
            ty: XrStructureType::REFERENCE_SPACE_CREATE_INFO,
            next: std::ptr::null(),
            reference_space_type: XrReferenceSpaceType::View,
            pose_in_reference_space: XrPosef::default(),
        };
        let r = unsafe { create_ref_space(self.session, &view_ci, &mut self.view_space) };
        if r != XrResult::SUCCESS {
            return Err(format!("xrCreateReferenceSpace(VIEW) failed: {r:?}"));
        }

        // Negotiate swapchain format
        let enum_fmt = self.dispatch.enumerate_swapchain_formats.unwrap();
        let mut fmt_count = 0u32;
        let _ = unsafe { enum_fmt(self.session, 0, &mut fmt_count, std::ptr::null_mut()) };
        let mut formats = vec![0i64; fmt_count as usize];
        if fmt_count > 0 {
            let _ = unsafe {
                enum_fmt(
                    self.session,
                    fmt_count,
                    &mut fmt_count,
                    formats.as_mut_ptr(),
                )
            };
        }
        const DXGI_FORMAT_R8G8B8A8_UNORM_SRGB: i64 = 29;
        const DXGI_FORMAT_R8G8B8A8_UNORM: i64 = 28;
        const DXGI_FORMAT_B8G8R8A8_UNORM_SRGB: i64 = 91;
        const VK_FORMAT_R8G8B8A8_SRGB: i64 = 43;
        const VK_FORMAT_B8G8R8A8_SRGB: i64 = 50;
        const VK_FORMAT_R8G8B8A8_UNORM: i64 = 37;

        let (chosen_fmt, chosen_wgpu) = match self.graphics_api {
            OpenXrGraphicsApi::D3D12 => {
                if formats.contains(&DXGI_FORMAT_R8G8B8A8_UNORM_SRGB) {
                    (DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb)
                } else if formats.contains(&DXGI_FORMAT_B8G8R8A8_UNORM_SRGB) {
                    (DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, wgpu::TextureFormat::Bgra8UnormSrgb)
                } else if formats.contains(&DXGI_FORMAT_R8G8B8A8_UNORM) {
                    (DXGI_FORMAT_R8G8B8A8_UNORM, wgpu::TextureFormat::Rgba8Unorm)
                } else {
                    (
                        formats.first().copied().unwrap_or(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB),
                        wgpu::TextureFormat::Rgba8UnormSrgb,
                    )
                }
            }
            OpenXrGraphicsApi::Vulkan | OpenXrGraphicsApi::Mock => {
                if formats.contains(&VK_FORMAT_R8G8B8A8_SRGB) {
                    (VK_FORMAT_R8G8B8A8_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb)
                } else if formats.contains(&VK_FORMAT_B8G8R8A8_SRGB) {
                    (VK_FORMAT_B8G8R8A8_SRGB, wgpu::TextureFormat::Bgra8UnormSrgb)
                } else if formats.contains(&VK_FORMAT_R8G8B8A8_UNORM) {
                    (VK_FORMAT_R8G8B8A8_UNORM, wgpu::TextureFormat::Rgba8Unorm)
                } else {
                    (
                        formats.first().copied().unwrap_or(VK_FORMAT_R8G8B8A8_SRGB),
                        wgpu::TextureFormat::Rgba8UnormSrgb,
                    )
                }
            }
        };
        self.swapchain_format = chosen_fmt;
        self.wgpu_format = chosen_wgpu;

        let create_sc = self.dispatch.create_swapchain.unwrap();
        let enum_sc_imgs = self.dispatch.enumerate_swapchain_images.unwrap();
        for eye in 0..2 {
            let sci = XrSwapchainCreateInfo {
                ty: XrStructureType::SWAPCHAIN_CREATE_INFO,
                next: std::ptr::null(),
                create_flags: 0,
                usage_flags: XR_SWAPCHAIN_USAGE_COLOR_ATTACHMENT_BIT
                    | XR_SWAPCHAIN_USAGE_TRANSFER_DST_BIT
                    | XR_SWAPCHAIN_USAGE_SAMPLED_BIT,
                format: chosen_fmt,
                sample_count: 1,
                width: self.eye_width,
                height: self.eye_height,
                face_count: 1,
                array_size: 1,
                mip_count: 1,
            };
            let r = unsafe { create_sc(self.session, &sci, &mut self.swapchains[eye]) };
            if r != XrResult::SUCCESS {
                return Err(format!("xrCreateSwapchain(eye={eye}) failed: {r:?}"));
            }
            let mut img_count = 0u32;
            let _ = unsafe {
                enum_sc_imgs(
                    self.swapchains[eye],
                    0,
                    &mut img_count,
                    std::ptr::null_mut(),
                )
            };
            if img_count > 0 {
                match self.graphics_api {
                    OpenXrGraphicsApi::D3D12 => {
                        #[cfg(windows)]
                        {
                            let mut imgs =
                                vec![XrSwapchainImageD3D12KHR::default(); img_count as usize];
                            let r = unsafe {
                                enum_sc_imgs(
                                    self.swapchains[eye],
                                    img_count,
                                    &mut img_count,
                                    imgs.as_mut_ptr() as *mut XrSwapchainImageBaseHeader,
                                )
                            };
                            if r != XrResult::SUCCESS {
                                return Err(format!(
                                    "xrEnumerateSwapchainImages(D3D12) failed: {r:?}"
                                ));
                            }
                            self.swapchain_images[eye] = imgs
                                .into_iter()
                                .map(|img| OpenXrSwapchainImage::D3D12(img.texture))
                                .collect();
                        }
                    }
                    OpenXrGraphicsApi::Vulkan => {
                        let mut imgs = vec![XrSwapchainImageVulkanKHR::default(); img_count as usize];
                        let r = unsafe {
                            enum_sc_imgs(
                                self.swapchains[eye],
                                img_count,
                                &mut img_count,
                                imgs.as_mut_ptr() as *mut XrSwapchainImageBaseHeader,
                            )
                        };
                        if r != XrResult::SUCCESS {
                            return Err(format!("xrEnumerateSwapchainImages(Vulkan) failed: {r:?}"));
                        }
                        self.swapchain_images[eye] = imgs
                            .into_iter()
                            .map(|img| OpenXrSwapchainImage::Vulkan(img.image))
                            .collect();
                    }
                    OpenXrGraphicsApi::Mock => {}
                }
            }
        }

        // Actions & interaction profile bindings (hands/controllers)
        let str_to_path = self.dispatch.string_to_path.unwrap();
        let make_path = |s: &CStr| -> Result<XrPath, String> {
            let mut p = XrPath::NULL;
            let r = unsafe { str_to_path(self.instance, s.as_ptr(), &mut p) };
            if r != XrResult::SUCCESS {
                Err(format!("xrStringToPath({}) failed: {r:?}", s.to_string_lossy()))
            } else {
                Ok(p)
            }
        };
        self.hand_paths[0] = make_path(c"/user/hand/left")?;
        self.hand_paths[1] = make_path(c"/user/hand/right")?;

        let mut asci = XrActionSetCreateInfo {
            ty: XrStructureType::ACTION_SET_CREATE_INFO,
            next: std::ptr::null(),
            action_set_name: [0; XR_MAX_ACTION_SET_NAME_SIZE],
            localized_action_set_name: [0; XR_MAX_LOCALIZED_ACTION_SET_NAME_SIZE],
            priority: 0,
        };
        write_cstr_buf(&mut asci.action_set_name, "aether_vr");
        write_cstr_buf(&mut asci.localized_action_set_name, "AetherEngine VR");
        let r = unsafe {
            (self.dispatch.create_action_set.unwrap())(self.instance, &asci, &mut self.action_set)
        };
        if r != XrResult::SUCCESS {
            return Err(format!("xrCreateActionSet failed: {r:?}"));
        }

        let create_act = self.dispatch.create_action.unwrap();
        let make_action = |action_set: XrActionSet,
                           name: &str,
                           loc: &str,
                           ty: XrActionType,
                           paths: &[XrPath]|
         -> Result<XrAction, String> {
            let mut aci = XrActionCreateInfo {
                ty: XrStructureType::ACTION_CREATE_INFO,
                next: std::ptr::null(),
                action_name: [0; XR_MAX_ACTION_NAME_SIZE],
                action_type: ty,
                count_subaction_paths: paths.len() as u32,
                subaction_paths: paths.as_ptr(),
                localized_action_name: [0; XR_MAX_LOCALIZED_ACTION_NAME_SIZE],
            };
            write_cstr_buf(&mut aci.action_name, name);
            write_cstr_buf(&mut aci.localized_action_name, loc);
            let mut act = XrAction::NULL;
            let r = unsafe { create_act(action_set, &aci, &mut act) };
            if r != XrResult::SUCCESS {
                Err(format!("xrCreateAction({name}) failed: {r:?}"))
            } else {
                Ok(act)
            }
        };
        self.hand_pose_action = make_action(
            self.action_set,
            "hand_pose",
            "Hand Pose",
            XrActionType::PoseInput,
            &self.hand_paths,
        )?;
        self.trigger_action = make_action(
            self.action_set,
            "trigger",
            "Trigger",
            XrActionType::FloatInput,
            &self.hand_paths,
        )?;
        self.grip_action = make_action(
            self.action_set,
            "grip",
            "Grip",
            XrActionType::FloatInput,
            &self.hand_paths,
        )?;
        self.thumbstick_action = make_action(
            self.action_set,
            "thumbstick",
            "Thumbstick",
            XrActionType::Vector2fInput,
            &self.hand_paths,
        )?;
        self.primary_btn_action = make_action(
            self.action_set,
            "primary_button",
            "Primary Button",
            XrActionType::BooleanInput,
            &self.hand_paths,
        )?;
        self.secondary_btn_action = make_action(
            self.action_set,
            "secondary_button",
            "Secondary Button",
            XrActionType::BooleanInput,
            &self.hand_paths,
        )?;

        // Suggest Oculus Touch + KHR Simple Controller bindings (best-effort for runtime compatibility)
        let suggest = self.dispatch.suggest_interaction_profile_bindings.unwrap();
        if let Ok(khr_profile) = make_path(c"/interaction_profiles/khr/simple_controller") {
            if let (Ok(lp), Ok(rp), Ok(ls), Ok(rs)) = (
                make_path(c"/user/hand/left/input/grip/pose"),
                make_path(c"/user/hand/right/input/grip/pose"),
                make_path(c"/user/hand/left/input/select/click"),
                make_path(c"/user/hand/right/input/select/click"),
            ) {
                let bindings = [
                    XrActionSuggestedBinding {
                        action: self.hand_pose_action,
                        binding: lp,
                    },
                    XrActionSuggestedBinding {
                        action: self.hand_pose_action,
                        binding: rp,
                    },
                    XrActionSuggestedBinding {
                        action: self.primary_btn_action,
                        binding: ls,
                    },
                    XrActionSuggestedBinding {
                        action: self.primary_btn_action,
                        binding: rs,
                    },
                ];
                let sb = XrInteractionProfileSuggestedBinding {
                    ty: XrStructureType::INTERACTION_PROFILE_SUGGESTED_BINDING,
                    next: std::ptr::null(),
                    interaction_profile: khr_profile,
                    count_suggested_bindings: bindings.len() as u32,
                    suggested_bindings: bindings.as_ptr(),
                };
                let _ = unsafe { suggest(self.instance, &sb) };
            }
        }
        if let Ok(touch_profile) = make_path(c"/interaction_profiles/oculus/touch_controller") {
            if let (
                Ok(lp),
                Ok(rp),
                Ok(lt),
                Ok(rt),
                Ok(lg),
                Ok(rg),
                Ok(lj),
                Ok(rj),
                Ok(x_btn),
                Ok(a_btn),
            ) = (
                make_path(c"/user/hand/left/input/grip/pose"),
                make_path(c"/user/hand/right/input/grip/pose"),
                make_path(c"/user/hand/left/input/trigger/value"),
                make_path(c"/user/hand/right/input/trigger/value"),
                make_path(c"/user/hand/left/input/squeeze/value"),
                make_path(c"/user/hand/right/input/squeeze/value"),
                make_path(c"/user/hand/left/input/thumbstick"),
                make_path(c"/user/hand/right/input/thumbstick"),
                make_path(c"/user/hand/left/input/x/click"),
                make_path(c"/user/hand/right/input/a/click"),
            ) {
                let bindings = [
                    XrActionSuggestedBinding {
                        action: self.hand_pose_action,
                        binding: lp,
                    },
                    XrActionSuggestedBinding {
                        action: self.hand_pose_action,
                        binding: rp,
                    },
                    XrActionSuggestedBinding {
                        action: self.trigger_action,
                        binding: lt,
                    },
                    XrActionSuggestedBinding {
                        action: self.trigger_action,
                        binding: rt,
                    },
                    XrActionSuggestedBinding {
                        action: self.grip_action,
                        binding: lg,
                    },
                    XrActionSuggestedBinding {
                        action: self.grip_action,
                        binding: rg,
                    },
                    XrActionSuggestedBinding {
                        action: self.thumbstick_action,
                        binding: lj,
                    },
                    XrActionSuggestedBinding {
                        action: self.thumbstick_action,
                        binding: rj,
                    },
                    XrActionSuggestedBinding {
                        action: self.primary_btn_action,
                        binding: x_btn,
                    },
                    XrActionSuggestedBinding {
                        action: self.primary_btn_action,
                        binding: a_btn,
                    },
                ];
                let sb = XrInteractionProfileSuggestedBinding {
                    ty: XrStructureType::INTERACTION_PROFILE_SUGGESTED_BINDING,
                    next: std::ptr::null(),
                    interaction_profile: touch_profile,
                    count_suggested_bindings: bindings.len() as u32,
                    suggested_bindings: bindings.as_ptr(),
                };
                let _ = unsafe { suggest(self.instance, &sb) };
            }
        }

        let create_action_space = self.dispatch.create_action_space.unwrap();
        for eye in 0..2 {
            let asci = XrActionSpaceCreateInfo {
                ty: XrStructureType::ACTION_SPACE_CREATE_INFO,
                next: std::ptr::null(),
                action: self.hand_pose_action,
                subaction_path: self.hand_paths[eye],
                pose_in_action_space: XrPosef::default(),
            };
            let _ = unsafe {
                create_action_space(self.session, &asci, &mut self.hand_spaces[eye])
            };
        }

        let attach = self.dispatch.attach_session_action_sets.unwrap();
        let attach_info = XrSessionActionSetsAttachInfo {
            ty: XrStructureType::SESSION_ACTION_SETS_ATTACH_INFO,
            next: std::ptr::null(),
            count_action_sets: 1,
            action_sets: &self.action_set,
        };
        let r = unsafe { attach(self.session, &attach_info) };
        if r != XrResult::SUCCESS {
            return Err(format!("xrAttachSessionActionSets failed: {r:?}"));
        }
        Ok(())
    }

    fn poll_events(&mut self) {
        let Some(poll_fn) = self.dispatch.poll_event else {
            return;
        };
        loop {
            let mut buf = XrEventDataBuffer::default();
            let r = unsafe { poll_fn(self.instance, &mut buf) };
            if r != XrResult::SUCCESS {
                break;
            }
            if buf.ty == XrStructureType::EVENT_DATA_SESSION_STATE_CHANGED {
                // SAFETY: `buf` starts with `XrEventDataBaseHeader` and `ty` identifies `XrEventDataSessionStateChanged`.
                let ev = unsafe {
                    &*(&buf as *const XrEventDataBuffer as *const XrEventDataSessionStateChanged)
                };
                self.session_state = ev.state;
                match ev.state {
                    XrSessionState::READY => {
                        if !self.session_running {
                            if let Some(begin_fn) = self.dispatch.begin_session {
                                let bi = XrSessionBeginInfo {
                                    ty: XrStructureType::SESSION_BEGIN_INFO,
                                    next: std::ptr::null(),
                                    primary_view_configuration_type:
                                        XrViewConfigurationType::PrimaryStereo,
                                };
                                if unsafe { begin_fn(self.session, &bi) } == XrResult::SUCCESS {
                                    self.session_running = true;
                                }
                            }
                        }
                    }
                    XrSessionState::STOPPING if self.session_running => {
                        if let Some(end_fn) = self.dispatch.end_session {
                            let _ = unsafe { end_fn(self.session) };
                        }
                        self.session_running = false;
                    }
                    _ => {}
                }
            }
        }
    }

    fn begin_frame(
        &mut self,
        znear: f32,
        zfar: f32,
        optics: &VrOpticsConfig,
    ) -> Result<(OpenXrFrameViews, OpenXrHandControllerState), RenderError> {
        self.poll_events();

        let wait_fn = self.dispatch.wait_frame.unwrap();
        let begin_fn = self.dispatch.begin_frame.unwrap();
        let locate_views_fn = self.dispatch.locate_views.unwrap();

        let fwi = XrFrameWaitInfo {
            ty: XrStructureType::FRAME_WAIT_INFO,
            next: std::ptr::null(),
        };
        let mut frame_state = XrFrameState::default();
        let r = unsafe { wait_fn(self.session, &fwi, &mut frame_state) };
        if r != XrResult::SUCCESS {
            return Err(RenderError::Surface("OpenXR xrWaitFrame failed"));
        }
        let fbi = XrFrameBeginInfo {
            ty: XrStructureType::FRAME_BEGIN_INFO,
            next: std::ptr::null(),
        };
        let r = unsafe { begin_fn(self.session, &fbi) };
        if !r.is_ok() {
            return Err(RenderError::Surface("OpenXR xrBeginFrame failed"));
        }

        let vli = XrViewLocateInfo {
            ty: XrStructureType::VIEW_LOCATE_INFO,
            next: std::ptr::null(),
            view_configuration_type: XrViewConfigurationType::PrimaryStereo,
            display_time: frame_state.predicted_display_time,
            space: self.app_space,
        };
        let mut view_state = XrViewState::default();
        let mut view_count = 0u32;
        let mut xr_views = [XrView::default(); 2];
        let _ = unsafe {
            locate_views_fn(
                self.session,
                &vli,
                &mut view_state,
                2,
                &mut view_count,
                xr_views.as_mut_ptr(),
            )
        };

        let left_pose = xr_views[0].pose;
        let right_pose = xr_views[1].pose;
        let left_fov = xr_views[0].fov;
        let right_fov = xr_views[1].fov;
        let left_vp = xr_fov_projection(left_fov, znear, zfar) * xr_pose_to_view_matrix(left_pose);
        let right_vp =
            xr_fov_projection(right_fov, znear, zfar) * xr_pose_to_view_matrix(right_pose);

        // Sync actions & sample tracked hand/controller poses & inputs
        let active_set = XrActiveActionSet {
            action_set: self.action_set,
            subaction_path: XrPath::NULL,
        };
        let sync_info = XrActionsSyncInfo {
            ty: XrStructureType::ACTIONS_SYNC_INFO,
            next: std::ptr::null(),
            count_active_action_sets: 1,
            active_action_sets: &active_set,
        };
        let _ = unsafe { (self.dispatch.sync_actions.unwrap())(self.session, &sync_info) };

        let mut hands = OpenXrHandControllerState {
            left_fovea_uv: optics.left_fovea_uv,
            right_fovea_uv: optics.right_fovea_uv,
            ..Default::default()
        };
        let locate_space_fn = self.dispatch.locate_space.unwrap();
        let get_pose_fn = self.dispatch.get_action_state_pose.unwrap();
        let get_float_fn = self.dispatch.get_action_state_float.unwrap();
        let get_bool_fn = self.dispatch.get_action_state_boolean.unwrap();

        for (eye, dst) in [&mut hands.left, &mut hands.right].into_iter().enumerate() {
            let sub = self.hand_paths[eye];
            let mut pose_state = XrActionStatePose::default();
            let gi_pose = XrActionStateGetInfo {
                ty: XrStructureType::ACTION_STATE_GET_INFO,
                next: std::ptr::null(),
                action: self.hand_pose_action,
                subaction_path: sub,
            };
            let _ = unsafe { get_pose_fn(self.session, &gi_pose, &mut pose_state) };
            if pose_state.is_active == XR_TRUE && self.hand_spaces[eye] != XrSpace::NULL {
                let mut loc = XrSpaceLocation::default();
                let _ = unsafe {
                    locate_space_fn(
                        self.hand_spaces[eye],
                        self.app_space,
                        frame_state.predicted_display_time,
                        &mut loc,
                    )
                };
                if (loc.location_flags
                    & (XR_SPACE_LOCATION_ORIENTATION_VALID_BIT
                        | XR_SPACE_LOCATION_POSITION_VALID_BIT))
                    != 0
                {
                    dst.pose_valid = true;
                    dst.position = [loc.pose.position.x, loc.pose.position.y, loc.pose.position.z];
                    dst.orientation = [
                        loc.pose.orientation.x,
                        loc.pose.orientation.y,
                        loc.pose.orientation.z,
                        loc.pose.orientation.w,
                    ];
                }
            }

            let mut trig = XrActionStateFloat::default();
            let gi_trig = XrActionStateGetInfo {
                action: self.trigger_action,
                subaction_path: sub,
                ..gi_pose
            };
            let _ = unsafe { get_float_fn(self.session, &gi_trig, &mut trig) };
            dst.trigger = trig.current_state;

            let mut grip = XrActionStateFloat::default();
            let gi_grip = XrActionStateGetInfo {
                action: self.grip_action,
                subaction_path: sub,
                ..gi_pose
            };
            let _ = unsafe { get_float_fn(self.session, &gi_grip, &mut grip) };
            dst.grip = grip.current_state;

            if let Some(get_v2_fn) = self.dispatch.get_action_state_vector2f {
                let mut v2 = XrActionStateVector2f::default();
                let gi_v2 = XrActionStateGetInfo {
                    action: self.thumbstick_action,
                    subaction_path: sub,
                    ..gi_pose
                };
                let _ = unsafe { get_v2_fn(self.session, &gi_v2, &mut v2) };
                dst.thumbstick = [v2.current_state.x, v2.current_state.y];
            }

            let mut b1 = XrActionStateBoolean::default();
            let gi_b1 = XrActionStateGetInfo {
                action: self.primary_btn_action,
                subaction_path: sub,
                ..gi_pose
            };
            let _ = unsafe { get_bool_fn(self.session, &gi_b1, &mut b1) };
            dst.primary_button = b1.current_state == XR_TRUE;

            let mut b2 = XrActionStateBoolean::default();
            let gi_b2 = XrActionStateGetInfo {
                action: self.secondary_btn_action,
                subaction_path: sub,
                ..gi_pose
            };
            let _ = unsafe { get_bool_fn(self.session, &gi_b2, &mut b2) };
            dst.secondary_button = b2.current_state == XR_TRUE;
        }

        let views = OpenXrFrameViews {
            predicted_display_time_ns: frame_state.predicted_display_time,
            should_render: frame_state.should_render == XR_TRUE,
            left_pose,
            right_pose,
            left_fov,
            right_fov,
            left_view_proj: left_vp,
            right_view_proj: right_vp,
            left_eye_pos: [
                left_pose.position.x,
                left_pose.position.y,
                left_pose.position.z,
            ],
            right_eye_pos: [
                right_pose.position.x,
                right_pose.position.y,
                right_pose.position.z,
            ],
            atw_delta_mat: optics.atw_delta_mat,
            left_fovea_uv: hands.left_fovea_uv,
            right_fovea_uv: hands.right_fovea_uv,
        };
        Ok((views, hands))
    }

    fn end_frame_with_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        left_eye_tex: &wgpu::Texture,
        right_eye_tex: &wgpu::Texture,
        views: &OpenXrFrameViews,
    ) -> Result<bool, RenderError> {
        let acq = self.dispatch.acquire_swapchain_image.unwrap();
        let wait = self.dispatch.wait_swapchain_image.unwrap();
        let rel = self.dispatch.release_swapchain_image.unwrap();
        let end_fn = self.dispatch.end_frame.unwrap();

        let mut submitted = false;
        let mut proj_views = [
            XrCompositionLayerProjectionView {
                ty: XrStructureType::COMPOSITION_LAYER_PROJECTION_VIEW,
                next: std::ptr::null(),
                pose: views.left_pose,
                fov: views.left_fov,
                sub_image: XrSwapchainSubImage {
                    swapchain: self.swapchains[0],
                    image_rect: XrRect2Di {
                        offset: XrOffset2Di { x: 0, y: 0 },
                        extent: XrExtent2Di {
                            width: self.eye_width as i32,
                            height: self.eye_height as i32,
                        },
                    },
                    image_array_index: 0,
                },
            },
            XrCompositionLayerProjectionView {
                ty: XrStructureType::COMPOSITION_LAYER_PROJECTION_VIEW,
                next: std::ptr::null(),
                pose: views.right_pose,
                fov: views.right_fov,
                sub_image: XrSwapchainSubImage {
                    swapchain: self.swapchains[1],
                    image_rect: XrRect2Di {
                        offset: XrOffset2Di { x: 0, y: 0 },
                        extent: XrExtent2Di {
                            width: self.eye_width as i32,
                            height: self.eye_height as i32,
                        },
                    },
                    image_array_index: 0,
                },
            },
        ];

        if views.should_render && self.session_running {
            let src_eyes = [left_eye_tex, right_eye_tex];
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-openxr-blit"),
            });
            let mut wrapped_textures = Vec::with_capacity(2);
            let mut acquired = [false; 2];

            for eye in 0..2 {
                let mut img_idx = 0u32;
                let ai = XrSwapchainImageAcquireInfo {
                    ty: XrStructureType::SWAPCHAIN_IMAGE_ACQUIRE_INFO,
                    next: std::ptr::null(),
                };
                if unsafe { acq(self.swapchains[eye], &ai, &mut img_idx) } != XrResult::SUCCESS {
                    continue;
                }
                let wi = XrSwapchainImageWaitInfo {
                    ty: XrStructureType::SWAPCHAIN_IMAGE_WAIT_INFO,
                    next: std::ptr::null(),
                    timeout: XR_INFINITE_DURATION,
                };
                if unsafe { wait(self.swapchains[eye], &wi) } != XrResult::SUCCESS {
                    let ri = XrSwapchainImageReleaseInfo {
                        ty: XrStructureType::SWAPCHAIN_IMAGE_RELEASE_INFO,
                        next: std::ptr::null(),
                    };
                    let _ = unsafe { rel(self.swapchains[eye], &ri) };
                    continue;
                }
                acquired[eye] = true;

                if let Some(&sc_img) = self.swapchain_images[eye].get(img_idx as usize) {
                    let size = wgpu::Extent3d {
                        width: self.eye_width,
                        height: self.eye_height,
                        depth_or_array_layers: 1,
                    };
                    let desc = wgpu::TextureDescriptor {
                        label: Some("aether-openxr-swapchain-wrap"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.wgpu_format,
                        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    };
                    let wrapped = match sc_img {
                        #[cfg(windows)]
                        OpenXrSwapchainImage::D3D12(raw_ptr) if !raw_ptr.is_null() => unsafe {
                            unsafe fn borrow_for_hal<T: windows_core::Interface>(
                                ptr: &*mut c_void,
                                _infer: unsafe fn(
                                    T,
                                    wgpu::TextureFormat,
                                    wgpu::TextureDimension,
                                    wgpu::Extent3d,
                                    u32,
                                    u32,
                                ) -> wgpu::hal::dx12::Texture,
                            ) -> Option<T> {
                                unsafe { T::from_raw_borrowed(ptr).cloned() }
                            }
                            borrow_for_hal(&raw_ptr, wgpu::hal::dx12::Device::texture_from_raw).map(
                                |res| {
                                    let hal_tex = wgpu::hal::dx12::Device::texture_from_raw(
                                        res,
                                        self.wgpu_format,
                                        wgpu::TextureDimension::D2,
                                        size,
                                        1,
                                        1,
                                    );
                                    device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                                        hal_tex,
                                        &desc,
                                        wgpu::TextureUses::COLOR_TARGET,
                                    )
                                },
                            )
                        },
                        OpenXrSwapchainImage::Vulkan(vk_img_raw) if vk_img_raw != 0 => unsafe {
                            use ash::vk::Handle;
                            device.as_hal::<wgpu::hal::api::Vulkan>().map(|vk_dev| {
                                let vk_image = ash::vk::Image::from_raw(vk_img_raw);
                                let hal_desc = wgpu::hal::TextureDescriptor {
                                    label: Some("aether-openxr-vk-swapchain"),
                                    size,
                                    mip_level_count: 1,
                                    sample_count: 1,
                                    dimension: wgpu::TextureDimension::D2,
                                    format: self.wgpu_format,
                                    usage: wgpu::TextureUses::COPY_DST
                                        | wgpu::TextureUses::COLOR_TARGET,
                                    memory_flags: wgpu::hal::MemoryFlags::empty(),
                                    view_formats: Vec::new(),
                                };
                                let hal_tex = vk_dev.texture_from_raw(
                                    vk_image,
                                    &hal_desc,
                                    None,
                                    wgpu::hal::vulkan::TextureMemory::External,
                                );
                                device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                                    hal_tex,
                                    &desc,
                                    wgpu::TextureUses::COLOR_TARGET,
                                )
                            })
                        },
                        _ => None,
                    };
                    if let Some(dst_tex) = wrapped {
                        encoder.copy_texture_to_texture(
                            src_eyes[eye].as_image_copy(),
                            dst_tex.as_image_copy(),
                            size,
                        );
                        wrapped_textures.push(dst_tex);
                    }
                }
            }
            if !wrapped_textures.is_empty() {
                queue.submit(Some(encoder.finish()));
                let _ = device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
            }
            drop(wrapped_textures);
            for (eye, &is_acq) in acquired.iter().enumerate() {
                if is_acq {
                    let ri = XrSwapchainImageReleaseInfo {
                        ty: XrStructureType::SWAPCHAIN_IMAGE_RELEASE_INFO,
                        next: std::ptr::null(),
                    };
                    let _ = unsafe { rel(self.swapchains[eye], &ri) };
                }
            }
            let layer = XrCompositionLayerProjection {
                ty: XrStructureType::COMPOSITION_LAYER_PROJECTION,
                next: std::ptr::null(),
                layer_flags: 0,
                space: self.app_space,
                view_count: 2,
                views: proj_views.as_mut_ptr(),
            };
            let layers = [&layer as *const XrCompositionLayerProjection
                as *const XrCompositionLayerBaseHeader];
            let fei = XrFrameEndInfo {
                ty: XrStructureType::FRAME_END_INFO,
                next: std::ptr::null(),
                display_time: views.predicted_display_time_ns,
                environment_blend_mode: XrEnvironmentBlendMode::Opaque,
                layer_count: 1,
                layers: layers.as_ptr(),
            };
            submitted = unsafe { end_fn(self.session, &fei) } == XrResult::SUCCESS;
        } else {
            let fei = XrFrameEndInfo {
                ty: XrStructureType::FRAME_END_INFO,
                next: std::ptr::null(),
                display_time: views.predicted_display_time_ns,
                environment_blend_mode: XrEnvironmentBlendMode::Opaque,
                layer_count: 0,
                layers: std::ptr::null(),
            };
            let _ = unsafe { end_fn(self.session, &fei) };
        }
        Ok(submitted)
    }
}

/// Unified OpenXR 1.0/1.1 VR session manager supporting both live OS runtimes and graceful
/// `HeadlessMock` fallback (with asymmetric stereo frustums, ETFR gaze, and tracked hands).
pub struct OpenXrSessionState {
    mode: OpenXrSessionMode,
    runtime_status: OpenXrRuntimeStatus,
    runtime_name: String,
    last_xr_result: Option<XrResult>,
    last_error: Option<String>,
    live: Option<OpenXrLiveRuntime>,
    optics: VrOpticsConfig,
    eye_width: u32,
    eye_height: u32,
    ipd_meters: f32,
    mock_head_pos: [f32; 3],
    mock_head_yaw_pitch_roll: [f32; 3],
    mock_hands: OpenXrHandControllerState,
    etfr_peripheral_scale: f32,
    last_views: Option<OpenXrFrameViews>,
    stereo_frames_submitted: u64,
}

impl OpenXrSessionState {
    /// Strict live-only OpenXR probe: returns `Err` when `openxr_loader.dll` is missing,
    /// `XR_ERROR_RUNTIME_UNAVAILABLE` occurs, or no HMD is attached.
    pub fn try_connect_live(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        eye_width: u32,
        eye_height: u32,
    ) -> Result<Self, RenderError> {
        let status = probe_openxr_runtime();
        let live = OpenXrLiveRuntime::connect(device, eye_width, eye_height).map_err(|(msg, _)| {
            RenderError::RequestDevice(format!("Live OpenXR connection failed: {msg}"))
        })?;
        let name = if live.system_name.is_empty() {
            "OpenXR Live HMD".to_string()
        } else {
            live.system_name.clone()
        };
        let ew = live.eye_width;
        let eh = live.eye_height;
        Ok(Self {
            mode: OpenXrSessionMode::LiveRuntime,
            runtime_status: status,
            runtime_name: name,
            last_xr_result: Some(XrResult::SUCCESS),
            last_error: None,
            live: Some(live),
            optics: VrOpticsConfig::default(),
            eye_width: ew,
            eye_height: eh,
            ipd_meters: 0.064,
            mock_head_pos: [0.0, 1.65, 3.0],
            mock_head_yaw_pitch_roll: [0.0, 0.0, 0.0],
            mock_hands: Self::default_mock_hands([0.0, 1.65, 3.0]),
            etfr_peripheral_scale: 0.72,
            last_views: None,
            stereo_frames_submitted: 0,
        })
    }

    /// Connect to a live OpenXR runtime if available, or fall back gracefully to `HeadlessMock`.
    pub fn connect_or_mock(
        device: Option<&wgpu::Device>,
        _queue: Option<&wgpu::Queue>,
        eye_width: u32,
        eye_height: u32,
    ) -> Self {
        let status = probe_openxr_runtime();
        // Unit tests (and runs with AETHER_OPENXR_MOCK set) never open a live runtime: an
        // installed but idle runtime can block session creation indefinitely.
        let live_allowed = !cfg!(test) && std::env::var_os("AETHER_OPENXR_MOCK").is_none();
        if let Some(dev) = device.filter(|_| live_allowed) {
            match OpenXrLiveRuntime::connect(dev, eye_width, eye_height) {
                Ok(live) => {
                    let name = if live.system_name.is_empty() {
                        "OpenXR Live HMD".to_string()
                    } else {
                        live.system_name.clone()
                    };
                    let ew = live.eye_width;
                    let eh = live.eye_height;
                    return Self {
                        mode: OpenXrSessionMode::LiveRuntime,
                        runtime_status: status,
                        runtime_name: name,
                        last_xr_result: Some(XrResult::SUCCESS),
                        last_error: None,
                        live: Some(live),
                        optics: VrOpticsConfig::default(),
                        eye_width: ew,
                        eye_height: eh,
                        ipd_meters: 0.064,
                        mock_head_pos: [0.0, 1.65, 3.0],
                        mock_head_yaw_pitch_roll: [0.0, 0.0, 0.0],
                        mock_hands: Self::default_mock_hands([0.0, 1.65, 3.0]),
                        etfr_peripheral_scale: 0.72,
                        last_views: None,
                        stereo_frames_submitted: 0,
                    };
                }
                Err((msg, xr_res)) => {
                    let mut mock = Self::new_mock(eye_width, eye_height);
                    mock.runtime_status = status;
                    mock.last_xr_result = xr_res.or(Some(XrResult::ERROR_RUNTIME_UNAVAILABLE));
                    mock.last_error = Some(msg);
                    return mock;
                }
            }
        }
        Self::new_mock(eye_width, eye_height)
    }

    /// Construct an explicit `HeadlessMock` OpenXR session for desktop/CI stereo verification.
    pub fn new_mock(eye_width: u32, eye_height: u32) -> Self {
        let ew = eye_width.max(16);
        let eh = eye_height.max(16);
        let head = [0.0, 1.65, 3.0];
        Self {
            mode: OpenXrSessionMode::HeadlessMock,
            runtime_status: probe_openxr_runtime(),
            runtime_name: "Aether HeadlessMock OpenXR 1.1".to_string(),
            last_xr_result: None,
            last_error: None,
            live: None,
            optics: VrOpticsConfig::default(),
            eye_width: ew,
            eye_height: eh,
            ipd_meters: 0.064,
            mock_head_pos: head,
            mock_head_yaw_pitch_roll: [0.0, 0.0, 0.0],
            mock_hands: Self::default_mock_hands(head),
            etfr_peripheral_scale: 0.72,
            last_views: None,
            stereo_frames_submitted: 0,
        }
    }

    fn default_mock_hands(head: [f32; 3]) -> OpenXrHandControllerState {
        OpenXrHandControllerState {
            left: OpenXrHandPose {
                pose_valid: true,
                position: [head[0] - 0.22, head[1] - 0.28, head[2] - 0.42],
                orientation: [0.0, 0.0, 0.0, 1.0],
                trigger: 0.0,
                grip: 0.0,
                thumbstick: [0.0, 0.0],
                primary_button: false,
                secondary_button: false,
            },
            right: OpenXrHandPose {
                pose_valid: true,
                position: [head[0] + 0.22, head[1] - 0.28, head[2] - 0.42],
                orientation: [0.0, 0.0, 0.0, 1.0],
                trigger: 0.0,
                grip: 0.0,
                thumbstick: [0.0, 0.0],
                primary_button: false,
                secondary_button: false,
            },
            eye_gaze_valid: true,
            left_fovea_uv: [0.5, 0.5],
            right_fovea_uv: [0.5, 0.5],
        }
    }

    pub fn mode(&self) -> OpenXrSessionMode {
        self.mode
    }

    pub fn runtime_status(&self) -> &OpenXrRuntimeStatus {
        &self.runtime_status
    }

    pub fn runtime_name(&self) -> &str {
        &self.runtime_name
    }

    pub fn last_xr_result(&self) -> Option<XrResult> {
        self.last_xr_result
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn eye_dimensions(&self) -> (u32, u32) {
        (self.eye_width, self.eye_height)
    }

    pub fn optics(&self) -> &VrOpticsConfig {
        &self.optics
    }

    pub fn optics_mut(&mut self) -> &mut VrOpticsConfig {
        &mut self.optics
    }

    pub fn set_optics(&mut self, optics: VrOpticsConfig) {
        self.optics = optics;
    }

    pub fn set_ipd_meters(&mut self, ipd_m: f32) {
        self.ipd_meters = ipd_m.clamp(0.045, 0.085);
    }

    pub fn set_etfr_peripheral_scale(&mut self, scale: f32) {
        self.etfr_peripheral_scale = scale.clamp(0.5, 1.0);
    }

    pub fn etfr_peripheral_scale(&self) -> f32 {
        self.etfr_peripheral_scale
    }

    pub fn set_mock_head_pose(&mut self, pos: [f32; 3], yaw_pitch_roll_rad: [f32; 3]) {
        self.mock_head_pos = pos;
        self.mock_head_yaw_pitch_roll = yaw_pitch_roll_rad;
    }

    pub fn set_mock_gaze(&mut self, left_fovea_uv: [f32; 2], right_fovea_uv: [f32; 2]) {
        self.optics.foveation_enabled = true;
        self.optics.left_fovea_uv = [
            left_fovea_uv[0].clamp(0.0, 1.0),
            left_fovea_uv[1].clamp(0.0, 1.0),
        ];
        self.optics.right_fovea_uv = [
            right_fovea_uv[0].clamp(0.0, 1.0),
            right_fovea_uv[1].clamp(0.0, 1.0),
        ];
        self.mock_hands.eye_gaze_valid = true;
        self.mock_hands.left_fovea_uv = self.optics.left_fovea_uv;
        self.mock_hands.right_fovea_uv = self.optics.right_fovea_uv;
    }

    pub fn set_mock_hand_input(&mut self, is_right: bool, state: OpenXrHandPose) {
        if is_right {
            self.mock_hands.right = state;
        } else {
            self.mock_hands.left = state;
        }
    }

    pub fn hand_controller_state(&self) -> &OpenXrHandControllerState {
        &self.mock_hands
    }

    pub fn last_views(&self) -> Option<&OpenXrFrameViews> {
        self.last_views.as_ref()
    }

    pub fn stereo_frames_submitted(&self) -> u64 {
        self.stereo_frames_submitted
    }

    pub fn system_id(&self) -> Option<XrSystemId> {
        self.live.as_ref().map(|l| l.system_id)
    }

    /// Begin an OpenXR stereo frame, returning predicted left/right poses, off-axis view-projections,
    /// and tracked hand/controller + gaze telemetry.
    pub fn begin_frame(
        &mut self,
        znear: f32,
        zfar: f32,
    ) -> Result<OpenXrFrameViews, RenderError> {
        let znear = znear.max(0.01);
        let zfar = zfar.max(znear + 1.0);
        if let Some(live) = self.live.as_mut() {
            let (views, hands) = live.begin_frame(znear, zfar, &self.optics)?;
            self.mock_hands = hands;
            self.optics.left_fovea_uv = views.left_fovea_uv;
            self.optics.right_fovea_uv = views.right_fovea_uv;
            self.last_views = Some(views);
            return Ok(views);
        }

        // HeadlessMock asymmetric stereo view computation
        let [yaw, pitch, roll] = self.mock_head_yaw_pitch_roll;
        let head_q = Quat::from_euler(glam::EulerRot::YXZ, yaw, pitch, roll);
        let head_pos = Vec3::from_array(self.mock_head_pos);
        let right_vec = head_q * Vec3::X;
        let half_ipd = 0.5 * self.ipd_meters;
        let left_pos = head_pos - right_vec * half_ipd;
        let right_pos = head_pos + right_vec * half_ipd;

        let to_xr_pose = |p: Vec3, q: Quat| XrPosef {
            orientation: XrQuaternionf {
                x: q.x,
                y: q.y,
                z: q.z,
                w: q.w,
            },
            position: XrVector3f {
                x: p.x,
                y: p.y,
                z: p.z,
            },
        };
        let left_pose = to_xr_pose(left_pos, head_q);
        let right_pose = to_xr_pose(right_pos, head_q);

        // Asymmetric HMD off-axis FOV (wider temporal outer angle than nasal inner angle)
        let left_fov = XrFovf {
            angle_left: -0.82,
            angle_right: 0.72,
            angle_up: 0.78,
            angle_down: -0.78,
        };
        let right_fov = XrFovf {
            angle_left: -0.72,
            angle_right: 0.82,
            angle_up: 0.78,
            angle_down: -0.78,
        };
        let left_vp = xr_fov_projection(left_fov, znear, zfar) * xr_pose_to_view_matrix(left_pose);
        let right_vp =
            xr_fov_projection(right_fov, znear, zfar) * xr_pose_to_view_matrix(right_pose);

        self.mock_hands.left_fovea_uv = self.optics.left_fovea_uv;
        self.mock_hands.right_fovea_uv = self.optics.right_fovea_uv;

        let views = OpenXrFrameViews {
            predicted_display_time_ns: ((self.stereo_frames_submitted + 1) as i64) * 11_111_111,
            should_render: true,
            left_pose,
            right_pose,
            left_fov,
            right_fov,
            left_view_proj: left_vp,
            right_view_proj: right_vp,
            left_eye_pos: left_pos.to_array(),
            right_eye_pos: right_pos.to_array(),
            atw_delta_mat: self.optics.atw_delta_mat,
            left_fovea_uv: self.optics.left_fovea_uv,
            right_fovea_uv: self.optics.right_fovea_uv,
        };
        self.last_views = Some(views);
        Ok(views)
    }

    /// Submit rendered Left/Right eye textures to the OpenXR swapchain when running live,
    /// and advance frame submission counters. Returns `true` if submitted to a live runtime.
    pub fn end_frame(
        &mut self,
        device: Option<&wgpu::Device>,
        queue: Option<&wgpu::Queue>,
        left_eye_tex: Option<&wgpu::Texture>,
        right_eye_tex: Option<&wgpu::Texture>,
        views: &OpenXrFrameViews,
    ) -> Result<bool, RenderError> {
        let submitted = if let (Some(live), Some(dev), Some(q), Some(lt), Some(rt)) = (
            self.live.as_mut(),
            device,
            queue,
            left_eye_tex,
            right_eye_tex,
        ) {
            live.end_frame_with_textures(dev, q, lt, rt, views)?
        } else {
            false
        };
        self.stereo_frames_submitted += 1;
        Ok(submitted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, size_of};
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn openxr_runtime_probe_is_safe_and_returns_valid_version() {
        let status = probe_openxr_runtime();
        assert_eq!(status.api_version, "1.1");
        if !status.loader_dll_found {
            assert!(status.simulation_fallback);
        }
    }

    #[test]
    fn openxr_c_abi_struct_layouts_match_khronos_spec() {
        assert_eq!(size_of::<XrInstance>(), size_of::<usize>());
        assert_eq!(size_of::<XrSession>(), size_of::<usize>());
        assert_eq!(size_of::<XrSpace>(), size_of::<usize>());
        assert_eq!(size_of::<XrSwapchain>(), size_of::<usize>());
        assert_eq!(size_of::<XrSystemId>(), 8);
        assert_eq!(size_of::<XrPath>(), 8);
        assert_eq!(size_of::<XrPosef>(), 28);
        assert_eq!(align_of::<XrPosef>(), 4);
        assert_eq!(size_of::<XrFovf>(), 16);
        assert_eq!(size_of::<XrView>(), 64);
        assert_eq!(align_of::<XrView>(), 8);
        assert_eq!(size_of::<XrSwapchainSubImage>(), 32);
        assert_eq!(size_of::<XrCompositionLayerProjectionView>(), 96);
        assert_eq!(align_of::<XrCompositionLayerProjectionView>(), 8);
        assert_eq!(size_of::<XrCompositionLayerProjection>(), 48);
        assert_eq!(size_of::<XrGraphicsBindingD3D12KHR>(), 32);
        assert_eq!(size_of::<XrSwapchainImageD3D12KHR>(), 24);
        assert_eq!(size_of::<XrGraphicsBindingVulkanKHR>(), 48);
        assert_eq!(size_of::<XrSwapchainImageVulkanKHR>(), 24);
        assert_eq!(size_of::<XrEventDataBuffer>(), 4016);
        assert_eq!(align_of::<XrEventDataBuffer>(), 8);
    }

    // ---- Isolated In-Test C-ABI Dispatch Probe ----
    static MOCK_CALLS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn mock_enum_ext(
        _layer: *const c_char,
        cap: u32,
        out_count: *mut u32,
        props: *mut XrExtensionProperties,
    ) -> XrResult {
        MOCK_CALLS.fetch_add(1, Ordering::Relaxed);
        unsafe { *out_count = 1 };
        if cap >= 1 && !props.is_null() {
            unsafe {
                (*props).ty = XrStructureType::EXTENSION_PROPERTIES;
                write_cstr_buf(&mut (*props).extension_name, "XR_KHR_D3D12_enable");
                (*props).extension_version = 9;
            }
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_instance(
        ci: *const XrInstanceCreateInfo,
        out: *mut XrInstance,
    ) -> XrResult {
        MOCK_CALLS.fetch_add(1, Ordering::Relaxed);
        assert_eq!(unsafe { (*ci).ty }, XrStructureType::INSTANCE_CREATE_INFO);
        unsafe { *out = XrInstance(0x1001) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_instance(inst: XrInstance) -> XrResult {
        assert_eq!(inst, XrInstance(0x1001));
        MOCK_CALLS.fetch_add(1, Ordering::Relaxed);
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_system(
        _inst: XrInstance,
        info: *const XrSystemGetInfo,
        out: *mut XrSystemId,
    ) -> XrResult {
        assert_eq!(unsafe { (*info).form_factor }, XrFormFactor::HeadMountedDisplay);
        unsafe { *out = XrSystemId(42) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_system_props(
        _inst: XrInstance,
        sys: XrSystemId,
        props: *mut XrSystemProperties,
    ) -> XrResult {
        assert_eq!(sys, XrSystemId(42));
        unsafe {
            (*props).system_id = sys;
            write_cstr_buf(&mut (*props).system_name, "MockTestHMD");
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_enum_view_cfg(
        _inst: XrInstance,
        _sys: XrSystemId,
        _vct: XrViewConfigurationType,
        cap: u32,
        out_count: *mut u32,
        views: *mut XrViewConfigurationView,
    ) -> XrResult {
        unsafe { *out_count = 2 };
        if cap >= 2 && !views.is_null() {
            for i in 0..2 {
                unsafe {
                    (*views.add(i)).recommended_image_rect_width = 1024;
                    (*views.add(i)).recommended_image_rect_height = 1024;
                }
            }
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_enum_formats(
        _s: XrSession,
        cap: u32,
        out_count: *mut u32,
        fmts: *mut i64,
    ) -> XrResult {
        unsafe { *out_count = 1 };
        if cap >= 1 && !fmts.is_null() {
            unsafe { *fmts = 29 };
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_session(
        _inst: XrInstance,
        ci: *const XrSessionCreateInfo,
        out: *mut XrSession,
    ) -> XrResult {
        assert_eq!(unsafe { (*ci).system_id }, XrSystemId(42));
        unsafe { *out = XrSession(0x2002) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_session(_s: XrSession) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_begin_session(
        _s: XrSession,
        bi: *const XrSessionBeginInfo,
    ) -> XrResult {
        assert_eq!(
            unsafe { (*bi).primary_view_configuration_type },
            XrViewConfigurationType::PrimaryStereo
        );
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_end_session(_s: XrSession) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_poll_event(
        _inst: XrInstance,
        _buf: *mut XrEventDataBuffer,
    ) -> XrResult {
        XrResult::EVENT_UNAVAILABLE
    }

    unsafe extern "system" fn mock_create_ref_space(
        _s: XrSession,
        _ci: *const XrReferenceSpaceCreateInfo,
        out: *mut XrSpace,
    ) -> XrResult {
        unsafe { *out = XrSpace(0x3003) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_action_space(
        _s: XrSession,
        _ci: *const XrActionSpaceCreateInfo,
        out: *mut XrSpace,
    ) -> XrResult {
        unsafe { *out = XrSpace(0x3004) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_space(_sp: XrSpace) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_swapchain(
        _s: XrSession,
        _ci: *const XrSwapchainCreateInfo,
        out: *mut XrSwapchain,
    ) -> XrResult {
        unsafe { *out = XrSwapchain(0x4004) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_swapchain(_sc: XrSwapchain) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_enum_sc_images(
        _sc: XrSwapchain,
        _cap: u32,
        out_count: *mut u32,
        _imgs: *mut XrSwapchainImageBaseHeader,
    ) -> XrResult {
        unsafe { *out_count = 0 };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_acq_sc(
        _sc: XrSwapchain,
        _ai: *const XrSwapchainImageAcquireInfo,
        idx: *mut u32,
    ) -> XrResult {
        unsafe { *idx = 0 };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_wait_sc(
        _sc: XrSwapchain,
        _wi: *const XrSwapchainImageWaitInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_rel_sc(
        _sc: XrSwapchain,
        _ri: *const XrSwapchainImageReleaseInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_wait_frame(
        _s: XrSession,
        _fwi: *const XrFrameWaitInfo,
        fs: *mut XrFrameState,
    ) -> XrResult {
        unsafe {
            (*fs).predicted_display_time = 123_456_789;
            (*fs).should_render = XR_TRUE;
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_begin_frame(
        _s: XrSession,
        _fbi: *const XrFrameBeginInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_end_frame(
        _s: XrSession,
        _fei: *const XrFrameEndInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_locate_views(
        _s: XrSession,
        _vli: *const XrViewLocateInfo,
        vs: *mut XrViewState,
        cap: u32,
        out_count: *mut u32,
        views: *mut XrView,
    ) -> XrResult {
        unsafe {
            (*vs).view_state_flags =
                XR_VIEW_STATE_ORIENTATION_VALID_BIT | XR_VIEW_STATE_POSITION_VALID_BIT;
            *out_count = 2;
            if cap >= 2 && !views.is_null() {
                (*views.add(0)).pose.position.x = -0.032;
                (*views.add(1)).pose.position.x = 0.032;
                (*views.add(0)).fov = XrFovf {
                    angle_left: -0.8,
                    angle_right: 0.7,
                    angle_up: 0.75,
                    angle_down: -0.75,
                };
                (*views.add(1)).fov = XrFovf {
                    angle_left: -0.7,
                    angle_right: 0.8,
                    angle_up: 0.75,
                    angle_down: -0.75,
                };
            }
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_locate_space(
        _sp: XrSpace,
        _base: XrSpace,
        _t: XrTime,
        loc: *mut XrSpaceLocation,
    ) -> XrResult {
        unsafe {
            (*loc).location_flags =
                XR_SPACE_LOCATION_ORIENTATION_VALID_BIT | XR_SPACE_LOCATION_POSITION_VALID_BIT;
            (*loc).pose.position = XrVector3f {
                x: 0.25,
                y: 1.2,
                z: -0.4,
            };
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_action_set(
        _inst: XrInstance,
        _ci: *const XrActionSetCreateInfo,
        out: *mut XrActionSet,
    ) -> XrResult {
        unsafe { *out = XrActionSet(0x5005) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_action_set(_as: XrActionSet) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_create_action(
        _as: XrActionSet,
        _ci: *const XrActionCreateInfo,
        out: *mut XrAction,
    ) -> XrResult {
        unsafe { *out = XrAction(0x6006) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_destroy_action(_a: XrAction) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_string_to_path(
        _inst: XrInstance,
        _s: *const c_char,
        out: *mut XrPath,
    ) -> XrResult {
        unsafe { *out = XrPath(77) };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_suggest_bindings(
        _inst: XrInstance,
        _sb: *const XrInteractionProfileSuggestedBinding,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_attach_action_sets(
        _s: XrSession,
        _ai: *const XrSessionActionSetsAttachInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_sync_actions(
        _s: XrSession,
        _si: *const XrActionsSyncInfo,
    ) -> XrResult {
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_pose(
        _s: XrSession,
        _gi: *const XrActionStateGetInfo,
        st: *mut XrActionStatePose,
    ) -> XrResult {
        unsafe { (*st).is_active = XR_TRUE };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_float(
        _s: XrSession,
        _gi: *const XrActionStateGetInfo,
        st: *mut XrActionStateFloat,
    ) -> XrResult {
        unsafe {
            (*st).is_active = XR_TRUE;
            (*st).current_state = 0.75;
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_bool(
        _s: XrSession,
        _gi: *const XrActionStateGetInfo,
        st: *mut XrActionStateBoolean,
    ) -> XrResult {
        unsafe {
            (*st).is_active = XR_TRUE;
            (*st).current_state = XR_TRUE;
        }
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_d3d12_req(
        _inst: XrInstance,
        _sys: XrSystemId,
        req: *mut XrGraphicsRequirementsD3D12KHR,
    ) -> XrResult {
        unsafe { (*req).min_feature_level = 0xB000 };
        XrResult::SUCCESS
    }

    unsafe extern "system" fn mock_get_instance_proc_addr(
        _instance: XrInstance,
        name: *const c_char,
        function: *mut Option<PfnXrVoidFunction>,
    ) -> XrResult {
        let s = unsafe { CStr::from_ptr(name) }.to_str().unwrap_or("");
        macro_rules! ret_fn {
            ($f:expr) => {{
                unsafe {
                    *function = Some(std::mem::transmute::<*const (), PfnXrVoidFunction>(
                        $f as *const (),
                    ))
                };
                return XrResult::SUCCESS;
            }};
        }
        match s {
            "xrEnumerateInstanceExtensionProperties" => ret_fn!(mock_enum_ext),
            "xrCreateInstance" => ret_fn!(mock_create_instance),
            "xrDestroyInstance" => ret_fn!(mock_destroy_instance),
            "xrGetSystem" => ret_fn!(mock_get_system),
            "xrGetSystemProperties" => ret_fn!(mock_get_system_props),
            "xrEnumerateViewConfigurationViews" => ret_fn!(mock_enum_view_cfg),
            "xrEnumerateSwapchainFormats" => ret_fn!(mock_enum_formats),
            "xrCreateSession" => ret_fn!(mock_create_session),
            "xrDestroySession" => ret_fn!(mock_destroy_session),
            "xrBeginSession" => ret_fn!(mock_begin_session),
            "xrEndSession" => ret_fn!(mock_end_session),
            "xrPollEvent" => ret_fn!(mock_poll_event),
            "xrCreateReferenceSpace" => ret_fn!(mock_create_ref_space),
            "xrCreateActionSpace" => ret_fn!(mock_create_action_space),
            "xrDestroySpace" => ret_fn!(mock_destroy_space),
            "xrCreateSwapchain" => ret_fn!(mock_create_swapchain),
            "xrDestroySwapchain" => ret_fn!(mock_destroy_swapchain),
            "xrEnumerateSwapchainImages" => ret_fn!(mock_enum_sc_images),
            "xrAcquireSwapchainImage" => ret_fn!(mock_acq_sc),
            "xrWaitSwapchainImage" => ret_fn!(mock_wait_sc),
            "xrReleaseSwapchainImage" => ret_fn!(mock_rel_sc),
            "xrWaitFrame" => ret_fn!(mock_wait_frame),
            "xrBeginFrame" => ret_fn!(mock_begin_frame),
            "xrEndFrame" => ret_fn!(mock_end_frame),
            "xrLocateViews" => ret_fn!(mock_locate_views),
            "xrLocateSpace" => ret_fn!(mock_locate_space),
            "xrCreateActionSet" => ret_fn!(mock_create_action_set),
            "xrDestroyActionSet" => ret_fn!(mock_destroy_action_set),
            "xrCreateAction" => ret_fn!(mock_create_action),
            "xrDestroyAction" => ret_fn!(mock_destroy_action),
            "xrStringToPath" => ret_fn!(mock_string_to_path),
            "xrSuggestInteractionProfileBindings" => ret_fn!(mock_suggest_bindings),
            "xrAttachSessionActionSets" => ret_fn!(mock_attach_action_sets),
            "xrSyncActions" => ret_fn!(mock_sync_actions),
            "xrGetActionStatePose" => ret_fn!(mock_get_pose),
            "xrGetActionStateFloat" => ret_fn!(mock_get_float),
            "xrGetActionStateBoolean" => ret_fn!(mock_get_bool),
            "xrGetD3D12GraphicsRequirementsKHR" => ret_fn!(mock_get_d3d12_req),
            _ => {
                unsafe { *function = None };
                XrResult::ERROR_EXTENSION_NOT_PRESENT
            }
        }
    }

    #[test]
    fn openxr_c_abi_dispatch_table_and_lifecycle_roundtrip() {
        MOCK_CALLS.store(0, Ordering::Relaxed);
        let mut dispatch = OpenXrDispatchTable::load_pre_instance(mock_get_instance_proc_addr)
            .expect("load_pre_instance");

        let mut ext_cnt = 0u32;
        assert_eq!(
            unsafe {
                (dispatch.enumerate_instance_extension_properties)(
                    std::ptr::null(),
                    0,
                    &mut ext_cnt,
                    std::ptr::null_mut(),
                )
            },
            XrResult::SUCCESS
        );
        assert_eq!(ext_cnt, 1);

        let app_info = XrApplicationInfo {
            application_name: [0; XR_MAX_APPLICATION_NAME_SIZE],
            application_version: 1,
            engine_name: [0; XR_MAX_ENGINE_NAME_SIZE],
            engine_version: 1,
            api_version: XR_API_VERSION_1_1,
        };
        let ici = XrInstanceCreateInfo {
            ty: XrStructureType::INSTANCE_CREATE_INFO,
            next: std::ptr::null(),
            create_flags: 0,
            application_info: app_info,
            enabled_api_layer_count: 0,
            enabled_api_layer_names: std::ptr::null(),
            enabled_extension_count: 0,
            enabled_extension_names: std::ptr::null(),
        };
        let mut instance = XrInstance::NULL;
        assert_eq!(
            unsafe { (dispatch.create_instance)(&ici, &mut instance) },
            XrResult::SUCCESS
        );
        assert_eq!(instance, XrInstance(0x1001));
        dispatch.load_instance(instance).expect("load_instance");

        let mut sys = XrSystemId::NULL;
        let sgi = XrSystemGetInfo {
            ty: XrStructureType::SYSTEM_GET_INFO,
            next: std::ptr::null(),
            form_factor: XrFormFactor::HeadMountedDisplay,
        };
        assert_eq!(
            unsafe { (dispatch.get_system.unwrap())(instance, &sgi, &mut sys) },
            XrResult::SUCCESS
        );
        let mut props = XrSystemProperties::default();
        assert_eq!(
            unsafe { (dispatch.get_system_properties.unwrap())(instance, sys, &mut props) },
            XrResult::SUCCESS
        );
        assert_eq!(read_cstr_buf(&props.system_name), "MockTestHMD");

        let mut req = XrGraphicsRequirementsD3D12KHR::default();
        assert_eq!(
            unsafe {
                (dispatch.get_d3d12_graphics_requirements_khr.unwrap())(instance, sys, &mut req)
            },
            XrResult::SUCCESS
        );
        assert_eq!(req.min_feature_level, 0xB000);

        let mut session = XrSession::NULL;
        let sci = XrSessionCreateInfo {
            ty: XrStructureType::SESSION_CREATE_INFO,
            next: std::ptr::null(),
            create_flags: 0,
            system_id: sys,
        };
        assert_eq!(
            unsafe { (dispatch.create_session.unwrap())(instance, &sci, &mut session) },
            XrResult::SUCCESS
        );
        let bi = XrSessionBeginInfo {
            ty: XrStructureType::SESSION_BEGIN_INFO,
            next: std::ptr::null(),
            primary_view_configuration_type: XrViewConfigurationType::PrimaryStereo,
        };
        assert_eq!(
            unsafe { (dispatch.begin_session.unwrap())(session, &bi) },
            XrResult::SUCCESS
        );

        let mut frame_state = XrFrameState::default();
        let fwi = XrFrameWaitInfo {
            ty: XrStructureType::FRAME_WAIT_INFO,
            next: std::ptr::null(),
        };
        assert_eq!(
            unsafe { (dispatch.wait_frame.unwrap())(session, &fwi, &mut frame_state) },
            XrResult::SUCCESS
        );
        assert_eq!(frame_state.predicted_display_time, 123_456_789);
        assert_eq!(frame_state.should_render, XR_TRUE);

        let mut vs = XrViewState::default();
        let mut vc = 0u32;
        let mut views = [XrView::default(); 2];
        let vli = XrViewLocateInfo {
            ty: XrStructureType::VIEW_LOCATE_INFO,
            next: std::ptr::null(),
            view_configuration_type: XrViewConfigurationType::PrimaryStereo,
            display_time: frame_state.predicted_display_time,
            space: XrSpace(0x3003),
        };
        assert_eq!(
            unsafe {
                (dispatch.locate_views.unwrap())(session, &vli, &mut vs, 2, &mut vc, views.as_mut_ptr())
            },
            XrResult::SUCCESS
        );
        assert_eq!(vc, 2);
        assert!((views[0].pose.position.x - (-0.032)).abs() < 1e-6);
        assert!((views[1].pose.position.x - 0.032).abs() < 1e-6);

        let mut float_st = XrActionStateFloat::default();
        let gi = XrActionStateGetInfo {
            ty: XrStructureType::ACTION_STATE_GET_INFO,
            next: std::ptr::null(),
            action: XrAction(0x6006),
            subaction_path: XrPath(77),
        };
        assert_eq!(
            unsafe { (dispatch.get_action_state_float.unwrap())(session, &gi, &mut float_st) },
            XrResult::SUCCESS
        );
        assert!((float_st.current_state - 0.75).abs() < 1e-6);

        assert_eq!(
            unsafe { (dispatch.end_session.unwrap())(session) },
            XrResult::SUCCESS
        );
        assert_eq!(
            unsafe { (dispatch.destroy_session.unwrap())(session) },
            XrResult::SUCCESS
        );
        assert_eq!(
            unsafe { (dispatch.destroy_instance.unwrap())(instance) },
            XrResult::SUCCESS
        );
        assert!(MOCK_CALLS.load(Ordering::Relaxed) >= 3);
    }

    #[test]
    fn openxr_missing_dll_graceful_fallback_and_strict_live_probe() {
        let status = probe_openxr_runtime();
        let mock = OpenXrSessionState::connect_or_mock(None, None, 320, 240);
        if !status.loader_dll_found {
            assert_eq!(mock.mode(), OpenXrSessionMode::HeadlessMock);
        }

        let mut session = OpenXrSessionState::new_mock(320, 240);
        session.set_mock_head_pose([0.0, 1.7, 3.0], [0.1, 0.0, 0.0]);
        session.set_mock_gaze([0.38, 0.44], [0.62, 0.44]);
        session.set_mock_hand_input(
            true,
            OpenXrHandPose {
                pose_valid: true,
                position: [0.3, 1.3, 2.5],
                orientation: [0.0, 0.0, 0.0, 1.0],
                trigger: 0.9,
                grip: 0.4,
                thumbstick: [0.5, -0.25],
                primary_button: true,
                secondary_button: false,
            },
        );
        let views = session.begin_frame(0.1, 200.0).expect("mock begin_frame");
        assert!(views.should_render);
        assert_ne!(views.left_view_proj, views.right_view_proj);
        assert_ne!(views.left_eye_pos, views.right_eye_pos);
        assert!((views.left_fovea_uv[0] - 0.38).abs() < 1e-6);
        assert!((views.right_fovea_uv[0] - 0.62).abs() < 1e-6);
        assert!(session.hand_controller_state().right.primary_button);
        assert!((session.hand_controller_state().right.trigger - 0.9).abs() < 1e-6);
        let submitted = session
            .end_frame(None, None, None, None, &views)
            .expect("mock end_frame");
        assert!(!submitted);
        assert_eq!(session.stereo_frames_submitted(), 1);
    }
}
