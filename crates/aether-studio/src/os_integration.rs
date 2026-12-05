use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// File dialog filter descriptor (e.g., `("Aether Scene", "*.aether")`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub label: String,
    pub pattern: String,
}

impl FileFilter {
    pub fn new(label: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            pattern: pattern.into(),
        }
    }

    pub fn aether_scene() -> Vec<Self> {
        vec![Self::new("Aether Scene (*.aether)", "*.aether")]
    }

    pub fn importable_assets() -> Vec<Self> {
        vec![
            Self::new(
                "3D Assets (*.glb;*.gltf;*.obj;*.fbx;*.stl;*.ply)",
                "*.glb;*.gltf;*.obj;*.fbx;*.stl;*.ply",
            ),
            Self::new("glTF / GLB (*.glb;*.gltf)", "*.glb;*.gltf"),
            Self::new("Wavefront OBJ (*.obj)", "*.obj"),
        ]
    }

    /// Everything a project's content library imports.
    pub fn content_files() -> Vec<Self> {
        vec![Self::new(
            "Content (glTF, FBX, OBJ, PNG, JPG, HDR, EXR)",
            "*.glb;*.gltf;*.fbx;*.obj;*.png;*.jpg;*.jpeg;*.tga;*.bmp;*.hdr;*.exr",
        )]
    }

    pub fn aetherport_bundles() -> Vec<Self> {
        vec![Self::new("AetherPort Bundle (*.aetherport)", "*.aetherport")]
    }

    pub fn apak_archives() -> Vec<Self> {
        vec![Self::new("Aether Package (*.apak)", "*.apak")]
    }
}

/// Abstract OS native file/folder dialog bridge (Win32 COM in production, mockable in tests).
pub trait OsDialogBridge: Send + Sync {
    fn open_file(
        &self,
        owner_hwnd: isize,
        title: &str,
        filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String>;

    fn save_file(
        &self,
        owner_hwnd: isize,
        title: &str,
        default_name: &str,
        default_ext: &str,
        filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String>;

    fn pick_folder(&self, owner_hwnd: isize, title: &str) -> Result<Option<PathBuf>, String>;
}

/// Deterministic mock dialog bridge for automated UI & integration tests.
#[derive(Clone, Debug, Default)]
pub struct MockDialogBridge {
    pub open_queue: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    pub save_queue: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    pub folder_queue: Arc<Mutex<VecDeque<Option<PathBuf>>>>,
    pub recorded_titles: Arc<Mutex<Vec<String>>>,
}

impl MockDialogBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_open_response(&self, path: Option<PathBuf>) {
        if let Ok(mut q) = self.open_queue.lock() {
            q.push_back(path);
        }
    }

    pub fn push_save_response(&self, path: Option<PathBuf>) {
        if let Ok(mut q) = self.save_queue.lock() {
            q.push_back(path);
        }
    }

    pub fn push_folder_response(&self, path: Option<PathBuf>) {
        if let Ok(mut q) = self.folder_queue.lock() {
            q.push_back(path);
        }
    }

    pub fn recorded_titles(&self) -> Vec<String> {
        self.recorded_titles
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl OsDialogBridge for MockDialogBridge {
    fn open_file(
        &self,
        _owner_hwnd: isize,
        title: &str,
        _filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        if let Ok(mut titles) = self.recorded_titles.lock() {
            titles.push(format!("open:{title}"));
        }
        Ok(self
            .open_queue
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .flatten())
    }

    fn save_file(
        &self,
        _owner_hwnd: isize,
        title: &str,
        _default_name: &str,
        _default_ext: &str,
        _filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        if let Ok(mut titles) = self.recorded_titles.lock() {
            titles.push(format!("save:{title}"));
        }
        Ok(self
            .save_queue
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .flatten())
    }

    fn pick_folder(&self, _owner_hwnd: isize, title: &str) -> Result<Option<PathBuf>, String> {
        if let Ok(mut titles) = self.recorded_titles.lock() {
            titles.push(format!("folder:{title}"));
        }
        Ok(self
            .folder_queue
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .flatten())
    }
}

/// Real Windows COM `IFileOpenDialog` / `IFileSaveDialog` implementation.
#[derive(Clone, Debug, Default)]
pub struct Win32ComDialogBridge;

#[cfg(windows)]
impl Win32ComDialogBridge {
    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn with_com_apartment<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let needs_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: {:?}", hr));
        }
        let res = f();
        if needs_uninit {
            CoUninitialize();
        }
        res
    }

    unsafe fn read_dialog_result(
        dialog: &windows::Win32::UI::Shell::IFileDialog,
    ) -> Result<Option<PathBuf>, String> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::SIGDN_FILESYSPATH;

        let item = match dialog.GetResult() {
            Ok(i) => i,
            Err(_) => return Ok(None),
        };
        let pwstr = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("IShellItem::GetDisplayName failed: {e}"))?;
        let mut len = 0usize;
        while *pwstr.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(pwstr.0, len);
        let path_str = String::from_utf16_lossy(slice);
        CoTaskMemFree(Some(pwstr.0 as *const _));
        Ok(Some(PathBuf::from(path_str)))
    }
}

#[cfg(windows)]
impl OsDialogBridge for Win32ComDialogBridge {
    fn open_file(
        &self,
        owner_hwnd: isize,
        title: &str,
        filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{
            FileOpenDialog, IFileDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_PATHMUSTEXIST,
        };

        unsafe {
            Self::with_com_apartment(|| {
                let open: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("CoCreateInstance(FileOpenDialog) failed: {e}"))?;
                let dialog: IFileDialog = open
                    .cast()
                    .map_err(|e| format!("cast to IFileDialog failed: {e}"))?;

                let title_w = Self::to_wide_null(title);
                let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));

                if let Ok(opts) = dialog.GetOptions() {
                    let _ = dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
                }

                let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = filters
                    .iter()
                    .map(|f| (Self::to_wide_null(&f.label), Self::to_wide_null(&f.pattern)))
                    .collect();
                let specs: Vec<COMDLG_FILTERSPEC> = wide_pairs
                    .iter()
                    .map(|(name, spec)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(name.as_ptr()),
                        pszSpec: PCWSTR(spec.as_ptr()),
                    })
                    .collect();
                if !specs.is_empty() {
                    let _ = dialog.SetFileTypes(&specs);
                }

                let owner = if owner_hwnd != 0 {
                    Some(HWND(owner_hwnd as *mut _))
                } else {
                    None
                };
                match dialog.Show(owner) {
                    Ok(()) => Self::read_dialog_result(&dialog),
                    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
                    Err(e) => Err(format!("FileOpenDialog::Show failed: {e}")),
                }
            })
        }
    }

    fn save_file(
        &self,
        owner_hwnd: isize,
        title: &str,
        default_name: &str,
        default_ext: &str,
        filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{
            FileSaveDialog, IFileDialog, IFileSaveDialog, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
        };

        unsafe {
            Self::with_com_apartment(|| {
                let save: IFileSaveDialog =
                    CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("CoCreateInstance(FileSaveDialog) failed: {e}"))?;
                let dialog: IFileDialog = save
                    .cast()
                    .map_err(|e| format!("cast to IFileDialog failed: {e}"))?;

                let title_w = Self::to_wide_null(title);
                let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
                if !default_name.is_empty() {
                    let name_w = Self::to_wide_null(default_name);
                    let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
                }
                if !default_ext.is_empty() {
                    let ext_w = Self::to_wide_null(default_ext.trim_start_matches('.'));
                    let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
                }
                if let Ok(opts) = dialog.GetOptions() {
                    let _ = dialog.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
                }

                let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = filters
                    .iter()
                    .map(|f| (Self::to_wide_null(&f.label), Self::to_wide_null(&f.pattern)))
                    .collect();
                let specs: Vec<COMDLG_FILTERSPEC> = wide_pairs
                    .iter()
                    .map(|(name, spec)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(name.as_ptr()),
                        pszSpec: PCWSTR(spec.as_ptr()),
                    })
                    .collect();
                if !specs.is_empty() {
                    let _ = dialog.SetFileTypes(&specs);
                }

                let owner = if owner_hwnd != 0 {
                    Some(HWND(owner_hwnd as *mut _))
                } else {
                    None
                };
                match dialog.Show(owner) {
                    Ok(()) => Self::read_dialog_result(&dialog),
                    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
                    Err(e) => Err(format!("FileSaveDialog::Show failed: {e}")),
                }
            })
        }
    }

    fn pick_folder(&self, owner_hwnd: isize, title: &str) -> Result<Option<PathBuf>, String> {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::{
            FileOpenDialog, IFileDialog, IFileOpenDialog, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        };

        unsafe {
            Self::with_com_apartment(|| {
                let open: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| format!("CoCreateInstance(FileOpenDialog) failed: {e}"))?;
                let dialog: IFileDialog = open
                    .cast()
                    .map_err(|e| format!("cast to IFileDialog failed: {e}"))?;

                let title_w = Self::to_wide_null(title);
                let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
                if let Ok(opts) = dialog.GetOptions() {
                    let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_PATHMUSTEXIST);
                }

                let owner = if owner_hwnd != 0 {
                    Some(HWND(owner_hwnd as *mut _))
                } else {
                    None
                };
                match dialog.Show(owner) {
                    Ok(()) => Self::read_dialog_result(&dialog),
                    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
                    Err(e) => Err(format!("FileOpenDialog(PickFolders)::Show failed: {e}")),
                }
            })
        }
    }
}

#[cfg(not(windows))]
impl OsDialogBridge for Win32ComDialogBridge {
    fn open_file(
        &self,
        _owner_hwnd: isize,
        _title: &str,
        _filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        Err("Win32 COM file dialogs are only available on Windows".to_string())
    }

    fn save_file(
        &self,
        _owner_hwnd: isize,
        _title: &str,
        _default_name: &str,
        _default_ext: &str,
        _filters: &[FileFilter],
    ) -> Result<Option<PathBuf>, String> {
        Err("Win32 COM file dialogs are only available on Windows".to_string())
    }

    fn pick_folder(&self, _owner_hwnd: isize, _title: &str) -> Result<Option<PathBuf>, String> {
        Err("Win32 COM folder dialogs are only available on Windows".to_string())
    }
}

/// Classification for OS-dropped files or Asset Browser selections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DroppedAssetKind {
    AetherScene,
    MeshAsset,
    AetherPort,
    Texture,
    Shader,
    ApakPackage,
    Unsupported,
}

impl DroppedAssetKind {
    pub fn classify(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "aether" => Self::AetherScene,
            "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" => Self::MeshAsset,
            "aetherport" => Self::AetherPort,
            "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "exr" => Self::Texture,
            "wgsl" => Self::Shader,
            "apak" => Self::ApakPackage,
            _ => Self::Unsupported,
        }
    }
}

/// Thread-safe FIFO queue of OS drag-and-drop file paths (`WM_DROPFILES`).
#[derive(Clone, Debug, Default)]
pub struct DropQueue {
    queue: Arc<Mutex<VecDeque<PathBuf>>>,
}

impl DropQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, path: PathBuf) {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(path);
        }
    }

    pub fn push_many(&self, paths: impl IntoIterator<Item = PathBuf>) {
        if let Ok(mut q) = self.queue.lock() {
            q.extend(paths);
        }
    }

    pub fn drain(&self) -> Vec<PathBuf> {
        self.queue
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.queue.lock().map(|q| q.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Summary of processing one OS-dropped file into `StudioApp`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DropDispatchResult {
    pub path: String,
    pub kind: DroppedAssetKind,
    pub imported_entities: usize,
    pub ok: bool,
    pub message: String,
}

/// Physical display monitor metadata gathered via Win32 `EnumDisplayMonitors` + `GetMonitorInfoW`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub device_name: String,
    /// Virtual desktop rectangle `[left, top, right, bottom]`.
    pub bounds: [i32; 4],
    /// Work area excluding taskbar `[left, top, right, bottom]`.
    pub work_area: [i32; 4],
    pub is_primary: bool,
    pub dpi_scale: f32,
}

impl MonitorInfo {
    pub fn width(&self) -> u32 {
        (self.bounds[2] - self.bounds[0]).max(1) as u32
    }

    pub fn height(&self) -> u32 {
        (self.bounds[3] - self.bounds[1]).max(1) as u32
    }
}

/// Enumerate all connected OS display monitors (`EnumDisplayMonitors` + `GetMonitorInfoW`).
#[cfg(windows)]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    use std::mem::size_of;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    unsafe extern "system" fn callback(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> windows::core::BOOL {
        let out = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut mi.monitorInfo).as_bool() {
            let end = mi
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(mi.szDevice.len());
            let device_name = String::from_utf16_lossy(&mi.szDevice[..end]);
            let r = mi.monitorInfo.rcMonitor;
            let w = mi.monitorInfo.rcWork;
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let dpi_scale = if GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok() {
                (dpi_x as f32 / 96.0).max(0.5)
            } else {
                1.0
            };
            out.push(MonitorInfo {
                index: out.len(),
                device_name,
                bounds: [r.left, r.top, r.right, r.bottom],
                work_area: [w.left, w.top, w.right, w.bottom],
                is_primary: (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
                dpi_scale,
            });
        }
        true.into()
    }

    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let ptr = (&mut monitors as *mut Vec<MonitorInfo>) as isize;
        let _ = EnumDisplayMonitors(None, None, Some(callback), LPARAM(ptr));
    }
    if monitors.is_empty() {
        monitors.push(MonitorInfo {
            index: 0,
            device_name: "DISPLAY0".to_string(),
            bounds: [0, 0, 1920, 1080],
            work_area: [0, 0, 1920, 1040],
            is_primary: true,
            dpi_scale: 1.0,
        });
    }
    monitors
}

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    vec![MonitorInfo {
        index: 0,
        device_name: "DISPLAY0".to_string(),
        bounds: [0, 0, 1920, 1080],
        work_area: [0, 0, 1920, 1040],
        is_primary: true,
        dpi_scale: 1.0,
    }]
}
