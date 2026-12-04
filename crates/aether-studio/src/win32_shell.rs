use crate::os_integration::DropQueue;
use std::collections::VecDeque;
use std::path::PathBuf;

/// Window events emitted by the native Win32 shell message pump.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    Resized { width: u32, height: u32 },
    DpiChanged { dpi: u32 },
    MouseMoved { x: f32, y: f32 },
    MouseButton { button: MouseButton, pressed: bool, x: f32, y: f32 },
    MouseWheel { delta: f32 },
    Key { vk: u32, pressed: bool },
    Char { ch: char },
    DroppedFiles(Vec<PathBuf>),
    CloseRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Enable Windows Per-Monitor V2 DPI awareness for crisp 4K/high-DPI rendering.
pub fn enable_per_monitor_dpi_awareness() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }
}

#[cfg(windows)]
mod win32_impl {
    use super::*;
    use std::ffi::c_void;
    use std::num::NonZeroIsize;
    use std::sync::Once;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetForegroundWindow, GetWindowLongPtrW, LoadCursorW, PeekMessageW,
        RegisterClassW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
        TranslateMessage, CW_USEDEFAULT, GWLP_USERDATA, IDC_ARROW, MINMAXINFO, MSG, PM_REMOVE,
        SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WM_CHAR, WM_CLOSE,
        WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KEYUP,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SIZE, WNDCLASSW, WS_CAPTION, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_SIZEBOX, WS_SYSMENU,
    };

    static REGISTER_CLASS: Once = Once::new();

    struct WindowUserData {
        events: VecDeque<WindowEvent>,
        drop_queue: Option<DropQueue>,
    }

    fn loword_i16(lparam: LPARAM) -> f32 {
        ((lparam.0 & 0xFFFF) as i16) as f32
    }

    fn hiword_i16(lparam: LPARAM) -> f32 {
        (((lparam.0 >> 16) & 0xFFFF) as i16) as f32
    }

    unsafe extern "system" fn studio_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_GETMINMAXINFO {
            if let Some(mmi) = (lparam.0 as *mut MINMAXINFO).as_mut() {
                mmi.ptMaxTrackSize.x = mmi.ptMaxTrackSize.x.max(16384);
                mmi.ptMaxTrackSize.y = mmi.ptMaxTrackSize.y.max(16384);
            }
            return LRESULT(0);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowUserData;
        if let Some(data) = ptr.as_mut() {
            match msg {
                WM_SIZE => {
                    let w = (lparam.0 & 0xFFFF) as u32;
                    let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                    data.events.push_back(WindowEvent::Resized { width: w, height: h });
                }
                WM_DPICHANGED => {
                    let dpi = (wparam.0 & 0xFFFF) as u32;
                    data.events.push_back(WindowEvent::DpiChanged { dpi });
                }
                WM_MOUSEMOVE => {
                    data.events.push_back(WindowEvent::MouseMoved {
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_LBUTTONDOWN => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Left,
                        pressed: true,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_LBUTTONUP => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Left,
                        pressed: false,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_RBUTTONDOWN => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Right,
                        pressed: true,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_RBUTTONUP => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Right,
                        pressed: false,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_MBUTTONDOWN => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Middle,
                        pressed: true,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_MBUTTONUP => {
                    data.events.push_back(WindowEvent::MouseButton {
                        button: MouseButton::Middle,
                        pressed: false,
                        x: loword_i16(lparam),
                        y: hiword_i16(lparam),
                    });
                }
                WM_MOUSEWHEEL => {
                    let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                    data.events.push_back(WindowEvent::MouseWheel { delta });
                }
                WM_KEYDOWN => {
                    data.events.push_back(WindowEvent::Key {
                        vk: wparam.0 as u32,
                        pressed: true,
                    });
                }
                WM_KEYUP => {
                    data.events.push_back(WindowEvent::Key {
                        vk: wparam.0 as u32,
                        pressed: false,
                    });
                }
                WM_CHAR => {
                    if let Some(ch) = char::from_u32(wparam.0 as u32) {
                        if !ch.is_control() {
                            data.events.push_back(WindowEvent::Char { ch });
                        }
                    }
                }
                WM_DROPFILES => {
                    let hdrop = HDROP(wparam.0 as *mut c_void);
                    let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
                    let mut paths = Vec::with_capacity(count as usize);
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, None);
                        if len > 0 {
                            let mut buf = vec![0u16; len as usize + 1];
                            let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
                            if copied > 0 {
                                paths.push(PathBuf::from(String::from_utf16_lossy(
                                    &buf[..copied as usize],
                                )));
                            }
                        }
                    }
                    DragFinish(hdrop);
                    if !paths.is_empty() {
                        if let Some(q) = &data.drop_queue {
                            q.push_many(paths.clone());
                        }
                        data.events.push_back(WindowEvent::DroppedFiles(paths));
                    }
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    // Defer DestroyWindow until caller drops wgpu::Surface cleanly.
                    data.events.push_back(WindowEvent::CloseRequested);
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    /// Native Win32 HWND wrapper with DPI awareness, DragAcceptFiles, and safe surface creation.
    pub struct Win32Window {
        hwnd: HWND,
        instance: HINSTANCE,
        user_data: *mut WindowUserData,
        destroyed: bool,
    }

    impl Win32Window {
        pub fn open(
            width: u32,
            height: u32,
            title: &str,
            visible: bool,
            origin_xy: Option<[i32; 2]>,
            drop_queue: Option<DropQueue>,
        ) -> Result<Self, String> {
            enable_per_monitor_dpi_awareness();
            unsafe {
                let module = GetModuleHandleW(None)
                    .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
                let instance = HINSTANCE(module.0);
                let class = w!("AetherStudioWindow");
                REGISTER_CLASS.call_once(|| {
                    if let Ok(cursor) = LoadCursorW(None, IDC_ARROW) {
                        let wc = WNDCLASSW {
                            lpfnWndProc: Some(studio_wnd_proc),
                            hInstance: instance,
                            hCursor: cursor,
                            lpszClassName: class,
                            ..Default::default()
                        };
                        let _ = RegisterClassW(&wc);
                    }
                });

                let style =
                    WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SIZEBOX;
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: width.max(1) as i32,
                    bottom: height.max(1) as i32,
                };
                AdjustWindowRect(&mut rect, style, false)
                    .map_err(|e| format!("AdjustWindowRect failed: {e}"))?;

                let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
                let (x, y) = match origin_xy {
                    Some([ox, oy]) => (ox, oy),
                    None => (CW_USEDEFAULT, CW_USEDEFAULT),
                };

                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    PCWSTR(title_w.as_ptr()),
                    style,
                    x,
                    y,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    None,
                    None,
                    Some(instance),
                    None,
                )
                .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

                let boxed = Box::new(WindowUserData {
                    events: VecDeque::new(),
                    drop_queue,
                });
                let user_data = Box::into_raw(boxed);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, user_data as isize);
                DragAcceptFiles(hwnd, true);
                let _ = ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });

                Ok(Self {
                    hwnd,
                    instance,
                    user_data,
                    destroyed: false,
                })
            }
        }

        pub fn hwnd_raw(&self) -> isize {
            self.hwnd.0 as isize
        }

        pub fn set_title(&self, title: &str) {
            let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let _ = SetWindowTextW(self.hwnd, PCWSTR(title_w.as_ptr()));
            }
        }

        pub fn set_position_size(&self, x: i32, y: i32, width: u32, height: u32) {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    x,
                    y,
                    width.max(1) as i32,
                    height.max(1) as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        pub fn client_size(&self) -> (u32, u32) {
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut rect);
            }
            (
                (rect.right - rect.left).max(0) as u32,
                (rect.bottom - rect.top).max(0) as u32,
            )
        }

        pub fn create_surface(&self, instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
            let raw_hwnd = NonZeroIsize::new(self.hwnd.0 as isize)
                .ok_or_else(|| "invalid Win32 HWND".to_string())?;
            let mut handle = Win32WindowHandle::new(raw_hwnd);
            handle.hinstance = NonZeroIsize::new(self.instance.0 as isize);
            unsafe {
                instance
                    .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                        raw_window_handle: RawWindowHandle::Win32(handle),
                        raw_display_handle: Some(RawDisplayHandle::Windows(
                            WindowsDisplayHandle::new(),
                        )),
                    })
                    .map_err(|e| format!("failed to create wgpu surface: {e}"))
            }
        }

        pub fn pump_events(&mut self) -> (Vec<WindowEvent>, bool) {
            let mut msg = MSG::default();
            let mut quit = false;
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let out = if let Some(data) = self.user_data.as_mut() {
                    data.events.drain(..).collect()
                } else {
                    Vec::new()
                };
                (out, quit)
            }
        }

        pub fn drain_window_events(&mut self) -> Vec<WindowEvent> {
            unsafe {
                if let Some(data) = self.user_data.as_mut() {
                    data.events.drain(..).collect()
                } else {
                    Vec::new()
                }
            }
        }

        pub fn is_key_down(&self, vk: i32) -> bool {
            unsafe { GetForegroundWindow() == self.hwnd && GetAsyncKeyState(vk) < 0 }
        }

        pub fn modifier_state() -> (bool, bool, bool) {
            unsafe {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                let alt = GetKeyState(VK_MENU.0 as i32) < 0;
                (ctrl, shift, alt)
            }
        }

        /// Destroy the Win32 HWND explicitly AFTER any `wgpu::Surface` referencing it is dropped.
        pub fn destroy_now(&mut self) {
            if !self.destroyed {
                self.destroyed = true;
                unsafe {
                    SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(self.hwnd);
                    if !self.user_data.is_null() {
                        drop(Box::from_raw(self.user_data));
                        self.user_data = std::ptr::null_mut();
                    }
                }
            }
        }
    }

    impl Drop for Win32Window {
        fn drop(&mut self) {
            self.destroy_now();
        }
    }
}

#[cfg(not(windows))]
mod win32_impl {
    use super::*;

    pub struct Win32Window {
        width: u32,
        height: u32,
        events: VecDeque<WindowEvent>,
    }

    impl Win32Window {
        pub fn open(
            width: u32,
            height: u32,
            _title: &str,
            _visible: bool,
            _origin_xy: Option<[i32; 2]>,
            _drop_queue: Option<DropQueue>,
        ) -> Result<Self, String> {
            Ok(Self {
                width: width.max(1),
                height: height.max(1),
                events: VecDeque::new(),
            })
        }

        pub fn hwnd_raw(&self) -> isize {
            0
        }

        pub fn set_title(&self, _title: &str) {}
        pub fn set_position_size(&self, _x: i32, _y: i32, _width: u32, _height: u32) {}

        pub fn client_size(&self) -> (u32, u32) {
            (self.width, self.height)
        }

        pub fn create_surface(&self, _instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
            Err("Win32 HWND surfaces require Windows".to_string())
        }

        pub fn pump_events(&mut self) -> (Vec<WindowEvent>, bool) {
            (self.events.drain(..).collect(), false)
        }

        pub fn drain_window_events(&mut self) -> Vec<WindowEvent> {
            self.events.drain(..).collect()
        }

        pub fn is_key_down(&self, _vk: i32) -> bool {
            false
        }

        pub fn modifier_state() -> (bool, bool, bool) {
            (false, false, false)
        }

        pub fn destroy_now(&mut self) {}
    }
}

pub use win32_impl::Win32Window;
