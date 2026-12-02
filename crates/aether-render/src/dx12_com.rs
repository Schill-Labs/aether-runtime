//! Minimal zero-dependency Windows D3D12 / DXGI COM vtable & Win32 loader helpers for pure-Rust
//! vendor SDK bridges (Intel XeSS SR & Intel XeFG). Vtable indices and IIDs match Windows 10 SDK
//! `d3d12.h` and `dxgi1_4.h` on x86_64.

#![allow(dead_code)]

use std::ffi::{c_char, c_void};
use std::ptr;
use windows_core::GUID;

pub const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
pub const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 0x0000_0102;
pub const INFINITE: u32 = 0xFFFF_FFFF;
pub const ERROR_TIMEOUT: u32 = 1460;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;

pub const D3D12_COMMAND_LIST_TYPE_DIRECT: i32 = 0;
pub const D3D12_FENCE_FLAG_NONE: i32 = 0;
pub const D3D12_RESOURCE_BARRIER_TYPE_TRANSITION: i32 = 0;
pub const D3D12_RESOURCE_BARRIER_FLAG_NONE: i32 = 0;
pub const D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES: u32 = 0xFFFF_FFFF;
pub const D3D12_RESOURCE_STATE_PRESENT: u32 = 0;
pub const D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
pub const D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE: u32 = 0x80;
pub const D3D12_RESOURCE_STATE_COPY_DEST: u32 = 0x400;
pub const D3D12_RESOURCE_STATE_COPY_SOURCE: u32 = 0x800;

pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 1 << 5;
pub const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
pub const DXGI_SCALING_STRETCH: u32 = 0;
pub const DXGI_ALPHA_MODE_IGNORE: u32 = 3;
pub const DXGI_MWA_NO_ALT_ENTER: u32 = 1 << 1;

pub const IID_ID3D12_COMMAND_QUEUE: GUID = GUID::from_u128(0x0ec870a6_5d7e_4c22_8cfc_5baae07616ed);
pub const IID_ID3D12_COMMAND_ALLOCATOR: GUID =
    GUID::from_u128(0x6102dee4_af59_4b09_b999_b44d73f09b24);
pub const IID_ID3D12_GRAPHICS_COMMAND_LIST: GUID =
    GUID::from_u128(0x5b160d0f_ac1b_4185_8ba8_b3ae42a5a455);
pub const IID_ID3D12_FENCE: GUID = GUID::from_u128(0x0a753dcf_c4d8_4b91_adf6_be5a60d95a76);
pub const IID_ID3D12_RESOURCE: GUID = GUID::from_u128(0x696442be_a72e_4059_bc79_5b5c98040fad);
pub const IID_IDXGIFACTORY4: GUID = GUID::from_u128(0x1bc6ea02_ef36_464f_bf0c_21ca39e5168a);
pub const IID_IDXGISWAPCHAIN3: GUID = GUID::from_u128(0x94d99bdb_f1f8_4ab0_b236_7da0170edab1);

#[inline]
pub const fn hresult_from_win32(code: u32) -> i32 {
    if code == 0 {
        0
    } else {
        ((code & 0xFFFF) | 0x8007_0000) as i32
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    pub fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    pub fn FreeLibrary(module: *mut c_void) -> i32;
    pub fn CreateEventW(
        attrs: *mut c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> *mut c_void;
    pub fn WaitForSingleObject(handle: *mut c_void, timeout_ms: u32) -> u32;
    pub fn CloseHandle(handle: *mut c_void) -> i32;
    pub fn GetLastError() -> u32;
    pub fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, size: u32) -> u32;
}

#[cfg(feature = "intel-xess-framegen")]
#[link(name = "dxgi")]
unsafe extern "system" {
    pub fn CreateDXGIFactory2(flags: u32, riid: *const GUID, factory: *mut *mut c_void) -> i32;
}

/// Safe RAII wrapper around a raw COM interface pointer (`IUnknown`).
pub struct ComPtr(*mut c_void);

unsafe impl Send for ComPtr {}

impl ComPtr {
    pub unsafe fn from_raw_owned(ptr: *mut c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }

    pub unsafe fn from_raw_borrowed(ptr: *mut c_void) -> Option<Self> {
        if ptr.is_null() {
            return None;
        }
        unsafe {
            let add_ref: unsafe extern "system" fn(*mut c_void) -> u32 = vtable_fn(ptr, 1);
            add_ref(ptr);
        }
        Some(Self(ptr))
    }

    pub fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 = vtable_fn(self.0, 2);
                release(self.0);
            }
        }
    }
}

/// RAII wrapper around a Win32 `HMODULE`.
pub struct Library(*mut c_void);

unsafe impl Send for Library {}

impl Library {
    pub unsafe fn load(wide_path: &[u16], flags: u32) -> Result<Self, i32> {
        let handle = unsafe { LoadLibraryExW(wide_path.as_ptr(), ptr::null_mut(), flags) };
        if handle.is_null() {
            Err(hresult_from_win32(unsafe { GetLastError() }))
        } else {
            Ok(Self(handle))
        }
    }

    pub unsafe fn symbol<T: Copy>(&self, name: &std::ffi::CStr) -> Result<T, i32> {
        let addr = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        if addr.is_null() {
            Err(hresult_from_win32(ERROR_PROC_NOT_FOUND))
        } else {
            Ok(unsafe { std::mem::transmute_copy(&addr) })
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }
}

/// RAII wrapper around a Win32 event `HANDLE`.
pub struct EventHandle(*mut c_void);

unsafe impl Send for EventHandle {}

impl EventHandle {
    pub fn create_auto_reset() -> Result<Self, i32> {
        let h = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
        if h.is_null() {
            Err(hresult_from_win32(unsafe { GetLastError() }))
        } else {
            Ok(Self(h))
        }
    }

    pub fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[inline]
unsafe fn vtable_fn<F: Copy>(this: *mut c_void, slot: usize) -> F {
    unsafe {
        let vtable = *(this as *const *const *const c_void);
        let entry = *vtable.add(slot);
        std::mem::transmute_copy(&entry)
    }
}

#[repr(C)]
pub struct D3d12CommandQueueDesc {
    pub ty: i32,
    pub priority: i32,
    pub flags: i32,
    pub node_mask: u32,
}

#[repr(C)]
pub struct D3d12ResourceTransitionBarrier {
    pub resource: *mut c_void,
    pub subresource: u32,
    pub state_before: u32,
    pub state_after: u32,
}

#[repr(C)]
pub struct D3d12ResourceBarrier {
    pub ty: i32,
    pub flags: i32,
    pub transition: D3d12ResourceTransitionBarrier,
}

#[repr(C)]
pub struct DxgiSampleDesc {
    pub count: u32,
    pub quality: u32,
}

#[repr(C)]
pub struct DxgiSwapChainDesc1 {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stereo: i32,
    pub sample_desc: DxgiSampleDesc,
    pub buffer_usage: u32,
    pub buffer_count: u32,
    pub scaling: u32,
    pub swap_effect: u32,
    pub alpha_mode: u32,
    pub flags: u32,
}

// ID3D12Device slots: [8] CreateCommandQueue, [9] CreateCommandAllocator,
// [12] CreateCommandList, [36] CreateFence, [37] GetDeviceRemovedReason.

pub unsafe fn device_create_command_queue(
    device: *mut c_void,
    desc: &D3d12CommandQueueDesc,
) -> Result<ComPtr, i32> {
    let mut out = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const D3d12CommandQueueDesc,
        *const GUID,
        *mut *mut c_void,
    ) -> i32 = unsafe { vtable_fn(device, 8) };
    let hr = unsafe { f(device, desc, &IID_ID3D12_COMMAND_QUEUE, &mut out) };
    if hr < 0 {
        return Err(hr);
    }
    unsafe { ComPtr::from_raw_owned(out) }.ok_or(-1)
}

pub unsafe fn device_create_command_allocator(device: *mut c_void, ty: i32) -> Result<ComPtr, i32> {
    let mut out = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, i32, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { vtable_fn(device, 9) };
    let hr = unsafe { f(device, ty, &IID_ID3D12_COMMAND_ALLOCATOR, &mut out) };
    if hr < 0 {
        return Err(hr);
    }
    unsafe { ComPtr::from_raw_owned(out) }.ok_or(-1)
}

pub unsafe fn device_create_command_list(
    device: *mut c_void,
    node_mask: u32,
    ty: i32,
    allocator: *mut c_void,
) -> Result<ComPtr, i32> {
    let mut out = ptr::null_mut();
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        i32,
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> i32 = unsafe { vtable_fn(device, 12) };
    let hr = unsafe {
        f(
            device,
            node_mask,
            ty,
            allocator,
            ptr::null_mut(),
            &IID_ID3D12_GRAPHICS_COMMAND_LIST,
            &mut out,
        )
    };
    if hr < 0 {
        return Err(hr);
    }
    unsafe { ComPtr::from_raw_owned(out) }.ok_or(-1)
}

pub unsafe fn device_create_fence(device: *mut c_void, initial: u64, flags: i32) -> Result<ComPtr, i32> {
    let mut out = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, u64, i32, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { vtable_fn(device, 36) };
    let hr = unsafe { f(device, initial, flags, &IID_ID3D12_FENCE, &mut out) };
    if hr < 0 {
        return Err(hr);
    }
    unsafe { ComPtr::from_raw_owned(out) }.ok_or(-1)
}

pub unsafe fn device_get_removed_reason(device: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { vtable_fn(device, 37) };
    unsafe { f(device) }
}

// ID3D12CommandQueue slots: [10] ExecuteCommandLists, [14] Signal.
pub unsafe fn queue_execute_command_lists(queue: *mut c_void, list: *mut c_void) {
    let lists = [list];
    let f: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
        unsafe { vtable_fn(queue, 10) };
    unsafe { f(queue, 1, lists.as_ptr()) };
}

pub unsafe fn queue_signal(queue: *mut c_void, fence: *mut c_void, value: u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> i32 =
        unsafe { vtable_fn(queue, 14) };
    unsafe { f(queue, fence, value) }
}

// ID3D12CommandAllocator slot [8] Reset.
pub unsafe fn allocator_reset(allocator: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { vtable_fn(allocator, 8) };
    unsafe { f(allocator) }
}

// ID3D12GraphicsCommandList slots: [9] Close, [10] Reset, [17] CopyResource, [26] ResourceBarrier.
pub unsafe fn cmdlist_close(list: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = unsafe { vtable_fn(list, 9) };
    unsafe { f(list) }
}

pub unsafe fn cmdlist_reset(list: *mut c_void, allocator: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32 =
        unsafe { vtable_fn(list, 10) };
    unsafe { f(list, allocator, ptr::null_mut()) }
}

pub unsafe fn cmdlist_copy_resource(list: *mut c_void, dst: *mut c_void, src: *mut c_void) {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) =
        unsafe { vtable_fn(list, 17) };
    unsafe { f(list, dst, src) };
}

pub unsafe fn cmdlist_resource_barrier(list: *mut c_void, barrier: &D3d12ResourceBarrier) {
    let f: unsafe extern "system" fn(*mut c_void, u32, *const D3d12ResourceBarrier) =
        unsafe { vtable_fn(list, 26) };
    unsafe { f(list, 1, barrier) };
}

// ID3D12Fence slots: [8] GetCompletedValue, [9] SetEventOnCompletion.
pub unsafe fn fence_get_completed_value(fence: *mut c_void) -> u64 {
    let f: unsafe extern "system" fn(*mut c_void) -> u64 = unsafe { vtable_fn(fence, 8) };
    unsafe { f(fence) }
}

pub unsafe fn fence_set_event_on_completion(
    fence: *mut c_void,
    value: u64,
    event: *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u64, *mut c_void) -> i32 =
        unsafe { vtable_fn(fence, 9) };
    unsafe { f(fence, value, event) }
}

pub unsafe fn wait_for_fence(
    device: *mut c_void,
    fence: *mut c_void,
    event: *mut c_void,
    target: u64,
    timeout_ms: u32,
) -> i32 {
    if unsafe { fence_get_completed_value(fence) } < target {
        let hr = unsafe { fence_set_event_on_completion(fence, target, event) };
        if hr < 0 {
            return hr;
        }
        let res = unsafe { WaitForSingleObject(event, timeout_ms) };
        if res != WAIT_OBJECT_0 {
            return hresult_from_win32(if res == WAIT_TIMEOUT {
                ERROR_TIMEOUT
            } else {
                unsafe { GetLastError() }
            });
        }
    }
    unsafe { device_get_removed_reason(device) }
}

// IDXGIFactory4 slot [8] MakeWindowAssociation.
pub unsafe fn factory_make_window_association(
    factory: *mut c_void,
    hwnd: *mut c_void,
    flags: u32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> i32 =
        unsafe { vtable_fn(factory, 8) };
    unsafe { f(factory, hwnd, flags) }
}

// IDXGISwapChain3 slots: [8] Present, [9] GetBuffer, [36] GetCurrentBackBufferIndex.
pub unsafe fn swapchain_present(swapchain: *mut c_void, sync_interval: u32, flags: u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 =
        unsafe { vtable_fn(swapchain, 8) };
    unsafe { f(swapchain, sync_interval, flags) }
}

pub unsafe fn swapchain_get_buffer(swapchain: *mut c_void, index: u32) -> Result<ComPtr, i32> {
    let mut out = ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { vtable_fn(swapchain, 9) };
    let hr = unsafe { f(swapchain, index, &IID_ID3D12_RESOURCE, &mut out) };
    if hr < 0 {
        return Err(hr);
    }
    unsafe { ComPtr::from_raw_owned(out) }.ok_or(-1)
}

pub unsafe fn swapchain_get_current_back_buffer_index(swapchain: *mut c_void) -> u32 {
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { vtable_fn(swapchain, 36) };
    unsafe { f(swapchain) }
}
