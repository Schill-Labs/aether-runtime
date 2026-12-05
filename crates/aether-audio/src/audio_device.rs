//! Live OS spatial audio output device with Windows WASAPI event-driven shared-mode
//! rendering, WinMM waveOut fallback, and deterministic `HeadlessNull` fallback for CI/headless
//! environments and non-Windows targets.

use crate::acoustics::AcousticWorld;
use crate::audio::AudioEngine;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioBackendKind {
    Wasapi,
    WinMm,
    Cpal,
    HeadlessNull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioEndpointInfo {
    pub id: String,
    pub is_default: bool,
    pub is_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioDeviceConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_frames: u32,
    pub prefer_headless: bool,
}

impl Default for AudioDeviceConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioRenderStats {
    pub backend: AudioBackendKind,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames_rendered: u64,
    pub callbacks: u64,
    pub device_errors: u32,
}

#[derive(Default)]
struct AudioStatsAtomic {
    frames_rendered: AtomicU64,
    callbacks: AtomicU64,
    device_errors: AtomicU32,
}

type RenderCallback = Box<dyn FnMut(&mut [f32], u32, u16) + Send>;

fn sanitize_config(config: AudioDeviceConfig) -> AudioDeviceConfig {
    AudioDeviceConfig {
        sample_rate: config.sample_rate.clamp(8_000, 384_000),
        channels: config.channels.clamp(1, 8),
        buffer_frames: config.buffer_frames.clamp(64, 65_536),
        prefer_headless: config.prefer_headless,
    }
}

pub struct AudioOutputDevice {
    backend: AudioBackendKind,
    sample_rate: u32,
    channels: u16,
    stop_flag: Arc<AtomicBool>,
    stats: Arc<AudioStatsAtomic>,
    thread: Option<JoinHandle<()>>,
    headless_cb: Option<RenderCallback>,
    #[cfg(feature = "cpal-output")]
    cpal_stream: Option<cpal::Stream>,
    #[cfg(windows)]
    wake_event: Option<Arc<win_audio::WakeEvent>>,
}

impl std::fmt::Debug for AudioOutputDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutputDevice")
            .field("backend", &self.backend)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("stats", &self.stats())
            .finish()
    }
}

/// Enumerate active audio render endpoints on the host OS (WASAPI + `cpal` fallback).
pub fn enumerate_output_devices() -> Vec<AudioEndpointInfo> {
    #[cfg(windows)]
    {
        let devs = win_audio::enumerate_output_devices_win();
        if !devs.is_empty() {
            return devs;
        }
    }
    cpal_audio::enumerate_output_devices_cpal()
}

fn env_prefers_headless() -> bool {
    std::env::var("AETHER_AUDIO_HEADLESS")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

impl AudioOutputDevice {
    /// Open an audio output device using WASAPI -> WinMM -> `cpal` -> `HeadlessNull` fallback.
    ///
    /// `render_fn` receives `(interleaved_stereo_f32, sample_rate, channels)`.
    pub fn open<F>(config: AudioDeviceConfig, render_fn: F) -> Result<Self, String>
    where
        F: FnMut(&mut [f32], u32, u16) + Send + 'static,
    {
        let config = sanitize_config(config);
        let cb: RenderCallback = Box::new(render_fn);
        if config.prefer_headless || env_prefers_headless() {
            return Ok(Self::from_headless(config, cb));
        }

        #[cfg(windows)]
        {
            match win_audio::try_start_wasapi(config, cb) {
                Ok(dev) => Ok(dev),
                Err((_err, returned_cb)) => match win_audio::try_start_winmm(config, returned_cb) {
                    Ok(dev) => Ok(dev),
                    Err((_err2, returned_cb2)) => match cpal_audio::try_start_cpal(config, returned_cb2) {
                        Ok(dev) => Ok(dev),
                        Err((_err3, returned_cb3)) => Ok(Self::from_headless(config, returned_cb3)),
                    },
                },
            }
        }

        #[cfg(not(windows))]
        {
            match cpal_audio::try_start_cpal(config, cb) {
                Ok(dev) => Ok(dev),
                Err((_err, returned_cb)) => Ok(Self::from_headless(config, returned_cb)),
            }
        }
    }

    /// Open a cross-platform `cpal` output stream explicitly (falling back to `HeadlessNull` if
    /// `prefer_headless` / `AETHER_AUDIO_HEADLESS=1` is set or no `cpal` device is available).
    pub fn open_cpal<F>(config: AudioDeviceConfig, render_fn: F) -> Result<Self, String>
    where
        F: FnMut(&mut [f32], u32, u16) + Send + 'static,
    {
        let config = sanitize_config(config);
        let cb: RenderCallback = Box::new(render_fn);
        if config.prefer_headless || env_prefers_headless() {
            return Ok(Self::from_headless(config, cb));
        }
        match cpal_audio::try_start_cpal(config, cb) {
            Ok(dev) => Ok(dev),
            Err((_err, returned_cb)) => Ok(Self::from_headless(config, returned_cb)),
        }
    }

    /// Open an audio output device driven directly by a shared `AudioEngine`.
    pub fn open_engine(
        config: AudioDeviceConfig,
        engine: Arc<Mutex<AudioEngine>>,
    ) -> Result<Self, String> {
        Self::open(config, move |out, sr, _ch| {
            if let Ok(mut eng) = engine.lock() {
                eng.sample_rate = sr.max(8_000);
                eng.mix_stereo_into(out);
            } else {
                out.fill(0.0);
            }
        })
    }

    /// Open an audio output device driven by shared `AudioMixer` and `AcousticWorld` state.
    pub fn open_mixer<F>(
        config: AudioDeviceConfig,
        mixer: Arc<Mutex<crate::acoustics::AudioMixer>>,
        acoustics: Arc<Mutex<AcousticWorld>>,
        mut render_fn: F,
    ) -> Result<Self, String>
    where
        F: FnMut(&mut crate::acoustics::AudioMixer, &mut AcousticWorld, &mut [f32], u32, u16)
            + Send
            + 'static,
    {
        Self::open(config, move |out, sr, ch| {
            let (Ok(mut m), Ok(mut a)) = (mixer.lock(), acoustics.lock()) else {
                out.fill(0.0);
                return;
            };
            render_fn(&mut m, &mut a, out, sr, ch);
        })
    }

    /// Open a deterministic `HeadlessNull` device for offline/unit-test rendering.
    pub fn open_headless<F>(config: AudioDeviceConfig, render_fn: F) -> Self
    where
        F: FnMut(&mut [f32], u32, u16) + Send + 'static,
    {
        let config = sanitize_config(config);
        Self::from_headless(config, Box::new(render_fn))
    }

    fn from_headless(config: AudioDeviceConfig, cb: RenderCallback) -> Self {
        let config = sanitize_config(config);
        Self {
            backend: AudioBackendKind::HeadlessNull,
            sample_rate: config.sample_rate,
            channels: 2,
            stop_flag: Arc::new(AtomicBool::new(false)),
            stats: Arc::new(AudioStatsAtomic::default()),
            thread: None,
            headless_cb: Some(cb),
            #[cfg(feature = "cpal-output")]
            cpal_stream: None,
            #[cfg(windows)]
            wake_event: None,
        }
    }

    pub fn backend(&self) -> AudioBackendKind {
        self.backend
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn stats(&self) -> AudioRenderStats {
        AudioRenderStats {
            backend: self.backend,
            sample_rate: self.sample_rate,
            channels: self.channels,
            frames_rendered: self.stats.frames_rendered.load(Ordering::Relaxed),
            callbacks: self.stats.callbacks.load(Ordering::Relaxed),
            device_errors: self.stats.device_errors.load(Ordering::Relaxed),
        }
    }

    /// Render `frames` stereo frames deterministically via the callback when running in
    /// `HeadlessNull` mode (returns silence if driving a live OS audio thread).
    pub fn render_headless_frames(&mut self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        if let Some(cb) = self.headless_cb.as_mut() {
            cb(&mut buf, self.sample_rate, self.channels);
            self.stats
                .frames_rendered
                .fetch_add(frames as u64, Ordering::Relaxed);
            self.stats.callbacks.fetch_add(1, Ordering::Relaxed);
        }
        buf
    }

    /// Signal the audio thread to stop and join it cleanly.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        #[cfg(feature = "cpal-output")]
        {
            self.cpal_stream = None;
        }
        #[cfg(windows)]
        if let Some(ev) = self.wake_event.as_ref() {
            ev.signal();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        #[cfg(windows)]
        {
            self.wake_event = None;
        }
    }
}

impl Drop for AudioOutputDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

// ============================================================================
// Windows WASAPI & WinMM Backend Implementation
// ============================================================================

#[cfg(windows)]
mod win_audio {
    use super::*;
    use core::ffi::c_void;
    use core::marker::PhantomData;
    use core::ptr::{null, null_mut};
    use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl, PWSTR};
    use windows_sys::Win32::Foundation::{
        CloseHandle, HANDLE, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Media::Audio::{
        eConsole, eRender, waveOutClose, waveOutGetNumDevs, waveOutOpen, waveOutPrepareHeader,
        waveOutReset, waveOutUnprepareHeader, waveOutWrite, AUDCLNT_BUFFERFLAGS_SILENT,
        AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, CALLBACK_EVENT, DEVICE_STATE,
        DEVICE_STATE_ACTIVE, EDataFlow, ERole, HWAVEOUT, MMDeviceEnumerator, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER,
        WHDR_DONE,
    };
    use windows_sys::Win32::Media::Multimedia::{
        KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
    };
    use windows_sys::Win32::Media::MMSYSERR_NOERROR;
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };
    use windows_sys::Win32::System::Threading::{SetEvent, WaitForSingleObject};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(
            lp_event_attributes: *const c_void,
            b_manual_reset: i32,
            b_initial_state: i32,
            lp_name: *const u16,
        ) -> HANDLE;
    }

    const KSDATAFORMAT_SUBTYPE_PCM: GUID =
        GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
    const SPEAKER_FRONT_LEFT: u32 = 0x1;
    const SPEAKER_FRONT_RIGHT: u32 = 0x2;

    const IID_IMMDEVICE_ENUMERATOR: GUID =
        GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
    const IID_IAUDIO_CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
    const IID_IAUDIO_RENDER_CLIENT: GUID =
        GUID::from_u128(0xf294acfc_3146_4483_a7bf_addca7c260e2);

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IMMDeviceEnumerator_Vtbl {
        base__: IUnknown_Vtbl,
        EnumAudioEndpoints: unsafe extern "system" fn(
            *mut c_void,
            EDataFlow,
            DEVICE_STATE,
            *mut *mut c_void,
        ) -> HRESULT,
        GetDefaultAudioEndpoint:
            unsafe extern "system" fn(*mut c_void, EDataFlow, ERole, *mut *mut c_void) -> HRESULT,
        GetDevice:
            unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> HRESULT,
        RegisterEndpointNotificationCallback:
            unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
        UnregisterEndpointNotificationCallback:
            unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IMMDeviceCollection_Vtbl {
        base__: IUnknown_Vtbl,
        GetCount: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        Item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IMMDevice_Vtbl {
        base__: IUnknown_Vtbl,
        Activate: unsafe extern "system" fn(
            *mut c_void,
            *const GUID,
            u32,
            *const c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        OpenPropertyStore:
            unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        GetId: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
        GetState: unsafe extern "system" fn(*mut c_void, *mut DEVICE_STATE) -> HRESULT,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IAudioClient_Vtbl {
        base__: IUnknown_Vtbl,
        Initialize: unsafe extern "system" fn(
            *mut c_void,
            AUDCLNT_SHAREMODE,
            u32,
            i64,
            i64,
            *const WAVEFORMATEX,
            *const GUID,
        ) -> HRESULT,
        GetBufferSize: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        GetStreamLatency: unsafe extern "system" fn(*mut c_void, *mut i64) -> HRESULT,
        GetCurrentPadding: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        IsFormatSupported: unsafe extern "system" fn(
            *mut c_void,
            AUDCLNT_SHAREMODE,
            *const WAVEFORMATEX,
            *mut *mut WAVEFORMATEX,
        ) -> HRESULT,
        GetMixFormat: unsafe extern "system" fn(*mut c_void, *mut *mut WAVEFORMATEX) -> HRESULT,
        GetDevicePeriod: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> HRESULT,
        Start: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        Stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        Reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        SetEventHandle: unsafe extern "system" fn(*mut c_void, HANDLE) -> HRESULT,
        GetService:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IAudioRenderClient_Vtbl {
        base__: IUnknown_Vtbl,
        GetBuffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HRESULT,
        ReleaseBuffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
    }

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    struct ComInitGuard {
        should_uninit: bool,
    }

    impl ComInitGuard {
        fn init_mta() -> Result<Self, HRESULT> {
            let hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(hr)
            }
        }
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ComPtr<V> {
        raw: *mut c_void,
        _marker: PhantomData<V>,
    }

    impl<V> ComPtr<V> {
        unsafe fn from_raw(raw: *mut c_void) -> Option<Self> {
            if raw.is_null() {
                None
            } else {
                Some(Self {
                    raw,
                    _marker: PhantomData,
                })
            }
        }

        unsafe fn vtbl(&self) -> &V {
            &**(self.raw as *const *const V)
        }
    }

    impl<V> Drop for ComPtr<V> {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe {
                    let unk = &**(self.raw as *const *const IUnknown_Vtbl);
                    (unk.Release)(self.raw);
                }
                self.raw = null_mut();
            }
        }
    }

    struct CoTaskMemGuard<T>(*mut T);

    impl<T> Drop for CoTaskMemGuard<T> {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CoTaskMemFree(self.0 as *const c_void) };
                self.0 = null_mut();
            }
        }
    }

    pub struct WakeEvent {
        handle: HANDLE,
    }

    // Win32 Event HANDLE is thread-safe to signal via SetEvent and wait via WaitForSingleObject.
    unsafe impl Send for WakeEvent {}
    unsafe impl Sync for WakeEvent {}

    impl WakeEvent {
        fn create() -> Result<Self, String> {
            let h = unsafe { CreateEventW(null(), 0, 0, null()) };
            if h.is_null() {
                Err("CreateEventW failed".to_string())
            } else {
                Ok(Self { handle: h })
            }
        }

        pub fn signal(&self) {
            unsafe {
                let _ = SetEvent(self.handle);
            }
        }

        fn raw(&self) -> HANDLE {
            self.handle
        }
    }

    impl Drop for WakeEvent {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
                self.handle = null_mut();
            }
        }
    }

    unsafe fn pwstr_to_string_and_free(ptr: PWSTR) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let _guard = CoTaskMemGuard(ptr);
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = core::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }

    pub fn enumerate_output_devices_win() -> Vec<AudioEndpointInfo> {
        let Ok(_com) = ComInitGuard::init_mta() else {
            return Vec::new();
        };

        let mut enum_raw: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &MMDeviceEnumerator,
                null_mut(),
                CLSCTX_ALL,
                &IID_IMMDEVICE_ENUMERATOR,
                &mut enum_raw,
            )
        };
        if hr < 0 {
            return Vec::new();
        }
        let Some(enumerator) = (unsafe { ComPtr::<IMMDeviceEnumerator_Vtbl>::from_raw(enum_raw) })
        else {
            return Vec::new();
        };

        let mut default_id = String::new();
        let mut def_raw: *mut c_void = null_mut();
        let hr_def = unsafe {
            (enumerator.vtbl().GetDefaultAudioEndpoint)(
                enumerator.raw,
                eRender,
                eConsole,
                &mut def_raw,
            )
        };
        if hr_def >= 0 {
            if let Some(def_dev) = unsafe { ComPtr::<IMMDevice_Vtbl>::from_raw(def_raw) } {
                let mut pw: PWSTR = null_mut();
                if unsafe { (def_dev.vtbl().GetId)(def_dev.raw, &mut pw) } >= 0 {
                    default_id = unsafe { pwstr_to_string_and_free(pw) };
                }
            }
        }

        let mut col_raw: *mut c_void = null_mut();
        let hr_col = unsafe {
            (enumerator.vtbl().EnumAudioEndpoints)(
                enumerator.raw,
                eRender,
                DEVICE_STATE_ACTIVE,
                &mut col_raw,
            )
        };
        if hr_col < 0 {
            return Vec::new();
        }
        let Some(collection) =
            (unsafe { ComPtr::<IMMDeviceCollection_Vtbl>::from_raw(col_raw) })
        else {
            return Vec::new();
        };

        let mut count: u32 = 0;
        if unsafe { (collection.vtbl().GetCount)(collection.raw, &mut count) } < 0 {
            return Vec::new();
        }

        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut dev_raw: *mut c_void = null_mut();
            if unsafe { (collection.vtbl().Item)(collection.raw, i, &mut dev_raw) } < 0 {
                continue;
            }
            let Some(dev) = (unsafe { ComPtr::<IMMDevice_Vtbl>::from_raw(dev_raw) }) else {
                continue;
            };
            let mut pw: PWSTR = null_mut();
            let id = if unsafe { (dev.vtbl().GetId)(dev.raw, &mut pw) } >= 0 {
                unsafe { pwstr_to_string_and_free(pw) }
            } else {
                continue;
            };
            let mut state: DEVICE_STATE = 0;
            let is_active = if unsafe { (dev.vtbl().GetState)(dev.raw, &mut state) } >= 0 {
                (state & DEVICE_STATE_ACTIVE) != 0
            } else {
                true
            };
            let is_default = !default_id.is_empty() && id == default_id;
            out.push(AudioEndpointInfo {
                id,
                is_default,
                is_active,
            });
        }
        out
    }

    #[derive(Clone, Copy)]
    enum SampleFormat {
        Float32,
        Pcm16,
    }

    fn inspect_wave_format(fmt_ptr: *const WAVEFORMATEX) -> Option<(u32, u16, SampleFormat)> {
        if fmt_ptr.is_null() {
            return None;
        }
        let wfx = unsafe { core::ptr::read_unaligned(fmt_ptr) };
        let sr = wfx.nSamplesPerSec;
        let ch = wfx.nChannels;
        let bits = wfx.wBitsPerSample;
        if sr == 0 || ch == 0 {
            return None;
        }
        if wfx.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT && bits == 32 {
            return Some((sr, ch, SampleFormat::Float32));
        }
        if wfx.wFormatTag as u32 == WAVE_FORMAT_PCM && bits == 16 {
            return Some((sr, ch, SampleFormat::Pcm16));
        }
        if wfx.wFormatTag == WAVE_FORMAT_EXTENSIBLE_TAG && wfx.cbSize >= 22 {
            let wfxe = unsafe { core::ptr::read_unaligned(fmt_ptr as *const WAVEFORMATEXTENSIBLE) };
            let subformat = wfxe.SubFormat;
            if guid_eq(&subformat, &KSDATAFORMAT_SUBTYPE_IEEE_FLOAT) && bits == 32 {
                return Some((sr, ch, SampleFormat::Float32));
            }
            if guid_eq(&subformat, &KSDATAFORMAT_SUBTYPE_PCM) && bits == 16 {
                return Some((sr, ch, SampleFormat::Pcm16));
            }
        }
        None
    }

    struct AudioClientStopGuard<'a> {
        client: &'a ComPtr<IAudioClient_Vtbl>,
    }

    impl Drop for AudioClientStopGuard<'_> {
        fn drop(&mut self) {
            unsafe {
                let _ = (self.client.vtbl().Stop)(self.client.raw);
            }
        }
    }

    #[cfg(test)]
    pub fn has_wave_out_devices() -> bool {
        unsafe { waveOutGetNumDevs() > 0 }
    }

    pub fn try_start_wasapi(
        config: AudioDeviceConfig,
        cb: RenderCallback,
    ) -> Result<AudioOutputDevice, (String, RenderCallback)> {
        let config = sanitize_config(config);
        let wake = match WakeEvent::create() {
            Ok(ev) => Arc::new(ev),
            Err(e) => return Err((e, cb)),
        };
        let wake_worker = Arc::clone(&wake);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);
        let stats = Arc::new(AudioStatsAtomic::default());
        let stats_worker = Arc::clone(&stats);
        let cb_slot = Arc::new(Mutex::new(Some(cb)));
        let cb_worker = Arc::clone(&cb_slot);

        let (tx, rx) = mpsc::sync_channel::<Result<(u32, u16), (String, RenderCallback)>>(1);

        let handle = std::thread::Builder::new()
            .name("aether-wasapi-audio".to_string())
            .spawn(move || {
                let Some(cb) = cb_worker.lock().ok().and_then(|mut g| g.take()) else {
                    let _ = tx.send(Err((
                        "WASAPI callback slot unavailable".to_string(),
                        Box::new(|_, _, _| {}),
                    )));
                    return;
                };
                run_wasapi_thread(config, cb, wake_worker, stop_worker, stats_worker, tx);
            });

        let handle = match handle {
            Ok(h) => h,
            Err(e) => {
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                return Err((format!("failed to spawn WASAPI thread: {e}"), recovered));
            }
        };

        match rx.recv() {
            Ok(Ok((sr, ch))) => Ok(AudioOutputDevice {
                backend: AudioBackendKind::Wasapi,
                sample_rate: sr,
                channels: ch,
                stop_flag,
                stats,
                thread: Some(handle),
                headless_cb: None,
                #[cfg(feature = "cpal-output")]
                cpal_stream: None,
                wake_event: Some(wake),
            }),
            Ok(Err((err, returned_cb))) => {
                let _ = handle.join();
                Err((err, returned_cb))
            }
            Err(_) => {
                let _ = handle.join();
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                Err(("WASAPI startup channel closed".to_string(), recovered))
            }
        }
    }

    fn run_wasapi_thread(
        config: AudioDeviceConfig,
        mut cb: RenderCallback,
        wake: Arc<WakeEvent>,
        stop_flag: Arc<AtomicBool>,
        stats: Arc<AudioStatsAtomic>,
        tx: mpsc::SyncSender<Result<(u32, u16), (String, RenderCallback)>>,
    ) {
        let Ok(_com) = ComInitGuard::init_mta() else {
            let _ = tx.send(Err(("CoInitializeEx failed".to_string(), cb)));
            return;
        };

        let mut enum_raw: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &MMDeviceEnumerator,
                null_mut(),
                CLSCTX_ALL,
                &IID_IMMDEVICE_ENUMERATOR,
                &mut enum_raw,
            )
        };
        if hr < 0 {
            let _ = tx.send(Err((format!("CoCreateInstance failed: 0x{hr:08x}"), cb)));
            return;
        }
        let Some(enumerator) = (unsafe { ComPtr::<IMMDeviceEnumerator_Vtbl>::from_raw(enum_raw) })
        else {
            let _ = tx.send(Err(("null IMMDeviceEnumerator".to_string(), cb)));
            return;
        };

        let mut dev_raw: *mut c_void = null_mut();
        let hr_dev = unsafe {
            (enumerator.vtbl().GetDefaultAudioEndpoint)(
                enumerator.raw,
                eRender,
                eConsole,
                &mut dev_raw,
            )
        };
        if hr_dev < 0 {
            let _ = tx.send(Err((
                format!("GetDefaultAudioEndpoint failed: 0x{hr_dev:08x}"),
                cb,
            )));
            return;
        }
        let Some(device) = (unsafe { ComPtr::<IMMDevice_Vtbl>::from_raw(dev_raw) }) else {
            let _ = tx.send(Err(("null IMMDevice".to_string(), cb)));
            return;
        };

        let mut client_raw: *mut c_void = null_mut();
        let hr_act = unsafe {
            (device.vtbl().Activate)(
                device.raw,
                &IID_IAUDIO_CLIENT,
                CLSCTX_ALL,
                null(),
                &mut client_raw,
            )
        };
        if hr_act < 0 {
            let _ = tx.send(Err((format!("Activate IAudioClient failed: 0x{hr_act:08x}"), cb)));
            return;
        }
        let Some(client) = (unsafe { ComPtr::<IAudioClient_Vtbl>::from_raw(client_raw) }) else {
            let _ = tx.send(Err(("null IAudioClient".to_string(), cb)));
            return;
        };

        let mut mix_fmt_raw: *mut WAVEFORMATEX = null_mut();
        let hr_fmt = unsafe { (client.vtbl().GetMixFormat)(client.raw, &mut mix_fmt_raw) };
        if hr_fmt < 0 || mix_fmt_raw.is_null() {
            let _ = tx.send(Err((format!("GetMixFormat failed: 0x{hr_fmt:08x}"), cb)));
            return;
        }
        let _mix_guard = CoTaskMemGuard(mix_fmt_raw);

        let config = sanitize_config(config);
        let req_sr = config.sample_rate;
        let req_ch: u16 = 2;
        let block_align = req_ch.saturating_mul(4);
        let target_fmt = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE_TAG,
                nChannels: req_ch,
                nSamplesPerSec: req_sr,
                nAvgBytesPerSec: req_sr.saturating_mul(u32::from(block_align)),
                nBlockAlign: block_align,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: 32,
            },
            dwChannelMask: SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };

        let hns_duration =
            (i64::from(config.buffer_frames.max(128)) * 10_000_000) / i64::from(req_sr);

        let flags_autoconv = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

        let mut active_fmt = (req_sr, req_ch, SampleFormat::Float32);
        let mut hr_init = unsafe {
            (client.vtbl().Initialize)(
                client.raw,
                AUDCLNT_SHAREMODE_SHARED,
                flags_autoconv,
                hns_duration,
                0,
                &target_fmt.Format,
                null(),
            )
        };
        if hr_init < 0 {
            hr_init = unsafe {
                (client.vtbl().Initialize)(
                    client.raw,
                    AUDCLNT_SHAREMODE_SHARED,
                    flags_autoconv,
                    0,
                    0,
                    &target_fmt.Format,
                    null(),
                )
            };
        }
        if hr_init < 0 {
            let Some(mix_info) = inspect_wave_format(mix_fmt_raw) else {
                let _ = tx.send(Err(("unsupported WASAPI mix format".to_string(), cb)));
                return;
            };
            active_fmt = mix_info;
            hr_init = unsafe {
                (client.vtbl().Initialize)(
                    client.raw,
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    0,
                    0,
                    mix_fmt_raw,
                    null(),
                )
            };
        }
        if hr_init < 0 {
            let _ = tx.send(Err((
                format!("IAudioClient::Initialize failed: 0x{hr_init:08x}"),
                cb,
            )));
            return;
        }

        let hr_ev = unsafe { (client.vtbl().SetEventHandle)(client.raw, wake.raw()) };
        if hr_ev < 0 {
            let _ = tx.send(Err((format!("SetEventHandle failed: 0x{hr_ev:08x}"), cb)));
            return;
        }

        let mut buffer_frames: u32 = 0;
        let hr_bs = unsafe { (client.vtbl().GetBufferSize)(client.raw, &mut buffer_frames) };
        if hr_bs < 0 || buffer_frames == 0 {
            let _ = tx.send(Err((format!("GetBufferSize failed: 0x{hr_bs:08x}"), cb)));
            return;
        }

        let mut render_raw: *mut c_void = null_mut();
        let hr_svc = unsafe {
            (client.vtbl().GetService)(client.raw, &IID_IAUDIO_RENDER_CLIENT, &mut render_raw)
        };
        if hr_svc < 0 {
            let _ = tx.send(Err((format!("GetService failed: 0x{hr_svc:08x}"), cb)));
            return;
        }
        let Some(render_client) =
            (unsafe { ComPtr::<IAudioRenderClient_Vtbl>::from_raw(render_raw) })
        else {
            let _ = tx.send(Err(("null IAudioRenderClient".to_string(), cb)));
            return;
        };

        // Pre-fill initial silence so WASAPI starts cleanly.
        let mut init_ptr: *mut u8 = null_mut();
        if unsafe {
            (render_client.vtbl().GetBuffer)(render_client.raw, buffer_frames, &mut init_ptr)
        } >= 0
        {
            let _ = unsafe {
                (render_client.vtbl().ReleaseBuffer)(
                    render_client.raw,
                    buffer_frames,
                    AUDCLNT_BUFFERFLAGS_SILENT as u32,
                )
            };
        }

        let hr_start = unsafe { (client.vtbl().Start)(client.raw) };
        if hr_start < 0 {
            let _ = tx.send(Err((
                format!("IAudioClient::Start failed: 0x{hr_start:08x}"),
                cb,
            )));
            return;
        }
        let _stop_guard = AudioClientStopGuard { client: &client };

        let (actual_sr, actual_ch, sample_fmt) = active_fmt;
        if tx.send(Ok((actual_sr, actual_ch))).is_err() {
            return;
        }

        let mut stereo_scratch = vec![0.0f32; buffer_frames as usize * 2];

        while !stop_flag.load(Ordering::Acquire) {
            let wait_res = unsafe { WaitForSingleObject(wake.raw(), 100) };
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            if wait_res != WAIT_OBJECT_0 {
                continue;
            }

            let mut padding: u32 = 0;
            let hr_pad = unsafe { (client.vtbl().GetCurrentPadding)(client.raw, &mut padding) };
            if hr_pad < 0 {
                stats.device_errors.fetch_add(1, Ordering::Relaxed);
                if hr_pad == AUDCLNT_E_DEVICE_INVALIDATED {
                    break;
                }
                continue;
            }
            let frames_avail = buffer_frames.saturating_sub(padding);
            if frames_avail == 0 {
                continue;
            }

            let mut out_ptr: *mut u8 = null_mut();
            let hr_buf =
                unsafe { (render_client.vtbl().GetBuffer)(render_client.raw, frames_avail, &mut out_ptr) };
            if hr_buf < 0 || out_ptr.is_null() {
                stats.device_errors.fetch_add(1, Ordering::Relaxed);
                if hr_buf == AUDCLNT_E_DEVICE_INVALIDATED {
                    break;
                }
                continue;
            }

            let frames_usize = frames_avail as usize;
            if stereo_scratch.len() < frames_usize * 2 {
                stereo_scratch.resize(frames_usize * 2, 0.0);
            }
            let stereo_slice = &mut stereo_scratch[..frames_usize * 2];
            stereo_slice.fill(0.0);
            cb(stereo_slice, actual_sr, 2);

            let ch_usize = usize::from(actual_ch);
            match sample_fmt {
                SampleFormat::Float32 => {
                    let dst = unsafe {
                        core::slice::from_raw_parts_mut(out_ptr as *mut f32, frames_usize * ch_usize)
                    };
                    write_stereo_to_f32(stereo_slice, dst, frames_usize, ch_usize);
                }
                SampleFormat::Pcm16 => {
                    let dst = unsafe {
                        core::slice::from_raw_parts_mut(out_ptr as *mut i16, frames_usize * ch_usize)
                    };
                    write_stereo_to_i16(stereo_slice, dst, frames_usize, ch_usize);
                }
            }

            let hr_rel =
                unsafe { (render_client.vtbl().ReleaseBuffer)(render_client.raw, frames_avail, 0) };
            if hr_rel < 0 {
                stats.device_errors.fetch_add(1, Ordering::Relaxed);
                break;
            }

            stats
                .frames_rendered
                .fetch_add(u64::from(frames_avail), Ordering::Relaxed);
            stats.callbacks.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn write_stereo_to_f32(src_stereo: &[f32], dst: &mut [f32], frames: usize, dst_ch: usize) {
        if dst_ch == 2 {
            dst[..frames * 2].copy_from_slice(&src_stereo[..frames * 2]);
            return;
        }
        for i in 0..frames {
            let l = src_stereo[i * 2];
            let r = src_stereo[i * 2 + 1];
            if dst_ch == 1 {
                dst[i] = 0.5 * (l + r);
            } else {
                let base = i * dst_ch;
                dst[base] = l;
                dst[base + 1] = r;
                for c in 2..dst_ch {
                    dst[base + c] = 0.0;
                }
            }
        }
    }

    fn write_stereo_to_i16(src_stereo: &[f32], dst: &mut [i16], frames: usize, dst_ch: usize) {
        let to_i16 = |v: f32| -> i16 { (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 };
        if dst_ch == 2 {
            for i in 0..frames * 2 {
                dst[i] = to_i16(src_stereo[i]);
            }
            return;
        }
        for i in 0..frames {
            let l = src_stereo[i * 2];
            let r = src_stereo[i * 2 + 1];
            if dst_ch == 1 {
                dst[i] = to_i16(0.5 * (l + r));
            } else {
                let base = i * dst_ch;
                dst[base] = to_i16(l);
                dst[base + 1] = to_i16(r);
                for c in 2..dst_ch {
                    dst[base + c] = 0;
                }
            }
        }
    }

    struct WaveOutGuard(HWAVEOUT);

    impl Drop for WaveOutGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = waveOutClose(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    pub fn try_start_winmm(
        config: AudioDeviceConfig,
        cb: RenderCallback,
    ) -> Result<AudioOutputDevice, (String, RenderCallback)> {
        let config = sanitize_config(config);
        if unsafe { waveOutGetNumDevs() } == 0 {
            return Err(("no WinMM waveOut devices available".to_string(), cb));
        }

        let wake = match WakeEvent::create() {
            Ok(ev) => Arc::new(ev),
            Err(e) => return Err((e, cb)),
        };
        let wake_worker = Arc::clone(&wake);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop_flag);
        let stats = Arc::new(AudioStatsAtomic::default());
        let stats_worker = Arc::clone(&stats);
        let cb_slot = Arc::new(Mutex::new(Some(cb)));
        let cb_worker = Arc::clone(&cb_slot);

        let (tx, rx) = mpsc::sync_channel::<Result<(u32, u16), (String, RenderCallback)>>(1);

        let handle = std::thread::Builder::new()
            .name("aether-winmm-audio".to_string())
            .spawn(move || {
                let Some(cb) = cb_worker.lock().ok().and_then(|mut g| g.take()) else {
                    let _ = tx.send(Err((
                        "WinMM callback slot unavailable".to_string(),
                        Box::new(|_, _, _| {}),
                    )));
                    return;
                };
                run_winmm_thread(config, cb, wake_worker, stop_worker, stats_worker, tx);
            });

        let handle = match handle {
            Ok(h) => h,
            Err(e) => {
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                return Err((format!("failed to spawn WinMM thread: {e}"), recovered));
            }
        };

        match rx.recv() {
            Ok(Ok((sr, ch))) => Ok(AudioOutputDevice {
                backend: AudioBackendKind::WinMm,
                sample_rate: sr,
                channels: ch,
                stop_flag,
                stats,
                thread: Some(handle),
                headless_cb: None,
                #[cfg(feature = "cpal-output")]
                cpal_stream: None,
                wake_event: Some(wake),
            }),
            Ok(Err((err, returned_cb))) => {
                let _ = handle.join();
                Err((err, returned_cb))
            }
            Err(_) => {
                let _ = handle.join();
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                Err(("WinMM startup channel closed".to_string(), recovered))
            }
        }
    }

    fn run_winmm_thread(
        config: AudioDeviceConfig,
        mut cb: RenderCallback,
        wake: Arc<WakeEvent>,
        stop_flag: Arc<AtomicBool>,
        stats: Arc<AudioStatsAtomic>,
        tx: mpsc::SyncSender<Result<(u32, u16), (String, RenderCallback)>>,
    ) {
        let config = sanitize_config(config);
        let sr = config.sample_rate;
        let ch: u16 = 2;
        let block_align = ch.saturating_mul(2);
        let wfx = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: ch,
            nSamplesPerSec: sr,
            nAvgBytesPerSec: sr.saturating_mul(u32::from(block_align)),
            nBlockAlign: block_align,
            wBitsPerSample: 16,
            cbSize: 0,
        };

        let mut hwo: HWAVEOUT = null_mut();
        let res = unsafe {
            waveOutOpen(
                &mut hwo,
                WAVE_MAPPER,
                &wfx,
                wake.raw() as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if res != MMSYSERR_NOERROR || hwo.is_null() {
            let _ = tx.send(Err((format!("waveOutOpen failed: {res}"), cb)));
            return;
        }
        let _wo_guard = WaveOutGuard(hwo);

        let frames = config.buffer_frames.clamp(256, 65_536) as usize;
        let samples_per_buf = frames.saturating_mul(usize::from(ch));
        let bytes_per_buf =
            u32::try_from(samples_per_buf.saturating_mul(core::mem::size_of::<i16>()))
                .unwrap_or(u32::MAX);

        let mut bufs = [
            vec![0i16; samples_per_buf].into_boxed_slice(),
            vec![0i16; samples_per_buf].into_boxed_slice(),
        ];
        let mut hdrs = [WAVEHDR::default(), WAVEHDR::default()];
        let mut stereo_scratch = vec![0.0f32; samples_per_buf];

        for idx in 0..2 {
            hdrs[idx].lpData = bufs[idx].as_mut_ptr() as *mut u8;
            hdrs[idx].dwBufferLength = bytes_per_buf;
            let prep = unsafe {
                waveOutPrepareHeader(hwo, &mut hdrs[idx], core::mem::size_of::<WAVEHDR>() as u32)
            };
            if prep != MMSYSERR_NOERROR {
                for prev_hdr in hdrs.iter_mut().take(idx) {
                    unsafe {
                        let _ = waveOutUnprepareHeader(
                            hwo,
                            prev_hdr,
                            core::mem::size_of::<WAVEHDR>() as u32,
                        );
                    }
                }
                let _ = tx.send(Err((format!("waveOutPrepareHeader failed: {prep}"), cb)));
                return;
            }
        }

        if tx.send(Ok((sr, ch))).is_err() {
            unsafe {
                let _ = waveOutReset(hwo);
                for hdr in &mut hdrs {
                    let _ = waveOutUnprepareHeader(hwo, hdr, core::mem::size_of::<WAVEHDR>() as u32);
                }
            }
            return;
        }

        for idx in 0..2 {
            stereo_scratch.fill(0.0);
            cb(&mut stereo_scratch, sr, ch);
            write_stereo_to_i16(&stereo_scratch, &mut bufs[idx], frames, usize::from(ch));
            let wr = unsafe {
                waveOutWrite(hwo, &mut hdrs[idx], core::mem::size_of::<WAVEHDR>() as u32)
            };
            if wr == MMSYSERR_NOERROR {
                stats
                    .frames_rendered
                    .fetch_add(frames as u64, Ordering::Relaxed);
                stats.callbacks.fetch_add(1, Ordering::Relaxed);
            } else {
                stats.device_errors.fetch_add(1, Ordering::Relaxed);
            }
        }

        while !stop_flag.load(Ordering::Acquire) {
            let _ = unsafe { WaitForSingleObject(wake.raw(), 50) };
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            for idx in 0..2 {
                let flags = unsafe { core::ptr::addr_of!(hdrs[idx].dwFlags).read_unaligned() };
                if (flags & WHDR_DONE) != 0 {
                    stereo_scratch.fill(0.0);
                    cb(&mut stereo_scratch, sr, ch);
                    write_stereo_to_i16(&stereo_scratch, &mut bufs[idx], frames, usize::from(ch));
                    let wr = unsafe {
                        waveOutWrite(hwo, &mut hdrs[idx], core::mem::size_of::<WAVEHDR>() as u32)
                    };
                    if wr == MMSYSERR_NOERROR {
                        stats
                            .frames_rendered
                            .fetch_add(frames as u64, Ordering::Relaxed);
                        stats.callbacks.fetch_add(1, Ordering::Relaxed);
                    } else {
                        stats.device_errors.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }

        unsafe {
            let _ = waveOutReset(hwo);
            for hdr in &mut hdrs {
                let _ = waveOutUnprepareHeader(hwo, hdr, core::mem::size_of::<WAVEHDR>() as u32);
            }
        }
    }
}

// ============================================================================
// Cross-Platform `cpal` Audio Backend
// ============================================================================

#[cfg(feature = "cpal-output")]
mod cpal_audio {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    pub fn enumerate_output_devices_cpal() -> Vec<AudioEndpointInfo> {
        let host = cpal::default_host();
        let default_id = host
            .default_output_device()
            .and_then(|d| d.id().ok().map(|id| id.to_string()));
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for dev in devices {
            let id = dev
                .id()
                .map(|i| i.to_string())
                .or_else(|_| dev.description().map(|d| d.name().to_string()))
                .unwrap_or_else(|_| dev.to_string());
            if id.is_empty() {
                continue;
            }
            let is_default = default_id.as_ref().is_some_and(|did| did == &id);
            out.push(AudioEndpointInfo {
                id,
                is_default,
                is_active: true,
            });
        }
        out
    }

    pub fn try_start_cpal(
        _config: AudioDeviceConfig,
        cb: RenderCallback,
    ) -> Result<AudioOutputDevice, (String, RenderCallback)> {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return Err(("cpal: no default output device".to_string(), cb));
        };
        let supported = match device.default_output_config() {
            Ok(cfg) => cfg,
            Err(e) => return Err((format!("cpal: default_output_config failed: {e}"), cb)),
        };

        let sample_format = supported.sample_format();
        let sr = supported.sample_rate().max(8_000);
        let ch = supported.channels().max(1);
        let stream_cfg = supported.config();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(AudioStatsAtomic::default());
        let cb_slot = Arc::new(Mutex::new(Some(cb)));

        let stop_err = Arc::clone(&stop_flag);
        let stats_err = Arc::clone(&stats);
        let err_cb = move |_err: cpal::Error| {
            let _ = &stop_err;
            stats_err.device_errors.fetch_add(1, Ordering::Relaxed);
        };

        let build_res = match sample_format {
            cpal::SampleFormat::F32 => {
                let cb_ref = Arc::clone(&cb_slot);
                let stop_ref = Arc::clone(&stop_flag);
                let stats_ref = Arc::clone(&stats);
                let mut stereo_scratch = Vec::<f32>::new();
                device.build_output_stream(
                    stream_cfg,
                    move |data: &mut [f32], _| {
                        let frames = data.len() / usize::from(ch);
                        if frames == 0 || stop_ref.load(Ordering::Acquire) {
                            data.fill(0.0);
                            return;
                        }
                        stereo_scratch.resize(frames * 2, 0.0);
                        stereo_scratch.fill(0.0);
                        if let Ok(mut guard) = cb_ref.lock() {
                            if let Some(func) = guard.as_mut() {
                                func(&mut stereo_scratch, sr, ch);
                            }
                        }
                        for f in 0..frames {
                            let l = stereo_scratch[f * 2];
                            let r = stereo_scratch[f * 2 + 1];
                            let base = f * usize::from(ch);
                            if ch == 1 {
                                data[base] = (l + r) * 0.5;
                            } else {
                                data[base] = l;
                                data[base + 1] = r;
                                for c in 2..usize::from(ch) {
                                    data[base + c] = 0.0;
                                }
                            }
                        }
                        stats_ref
                            .frames_rendered
                            .fetch_add(frames as u64, Ordering::Relaxed);
                        stats_ref.callbacks.fetch_add(1, Ordering::Relaxed);
                    },
                    err_cb,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let cb_ref = Arc::clone(&cb_slot);
                let stop_ref = Arc::clone(&stop_flag);
                let stats_ref = Arc::clone(&stats);
                let mut stereo_scratch = Vec::<f32>::new();
                device.build_output_stream(
                    stream_cfg,
                    move |data: &mut [i16], _| {
                        let frames = data.len() / usize::from(ch);
                        if frames == 0 || stop_ref.load(Ordering::Acquire) {
                            data.fill(0);
                            return;
                        }
                        stereo_scratch.resize(frames * 2, 0.0);
                        stereo_scratch.fill(0.0);
                        if let Ok(mut guard) = cb_ref.lock() {
                            if let Some(func) = guard.as_mut() {
                                func(&mut stereo_scratch, sr, ch);
                            }
                        }
                        let to_i16 = |s: f32| -> i16 {
                            let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                            (v * 32767.0).round() as i16
                        };
                        for f in 0..frames {
                            let l = stereo_scratch[f * 2];
                            let r = stereo_scratch[f * 2 + 1];
                            let base = f * usize::from(ch);
                            if ch == 1 {
                                data[base] = to_i16((l + r) * 0.5);
                            } else {
                                data[base] = to_i16(l);
                                data[base + 1] = to_i16(r);
                                for c in 2..usize::from(ch) {
                                    data[base + c] = 0;
                                }
                            }
                        }
                        stats_ref
                            .frames_rendered
                            .fetch_add(frames as u64, Ordering::Relaxed);
                        stats_ref.callbacks.fetch_add(1, Ordering::Relaxed);
                    },
                    err_cb,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let cb_ref = Arc::clone(&cb_slot);
                let stop_ref = Arc::clone(&stop_flag);
                let stats_ref = Arc::clone(&stats);
                let mut stereo_scratch = Vec::<f32>::new();
                device.build_output_stream(
                    stream_cfg,
                    move |data: &mut [u16], _| {
                        let frames = data.len() / usize::from(ch);
                        if frames == 0 || stop_ref.load(Ordering::Acquire) {
                            data.fill(u16::MAX / 2);
                            return;
                        }
                        stereo_scratch.resize(frames * 2, 0.0);
                        stereo_scratch.fill(0.0);
                        if let Ok(mut guard) = cb_ref.lock() {
                            if let Some(func) = guard.as_mut() {
                                func(&mut stereo_scratch, sr, ch);
                            }
                        }
                        let to_u16 = |s: f32| -> u16 {
                            let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                            ((v * 0.5 + 0.5) * 65535.0).round() as u16
                        };
                        for f in 0..frames {
                            let l = stereo_scratch[f * 2];
                            let r = stereo_scratch[f * 2 + 1];
                            let base = f * usize::from(ch);
                            if ch == 1 {
                                data[base] = to_u16((l + r) * 0.5);
                            } else {
                                data[base] = to_u16(l);
                                data[base + 1] = to_u16(r);
                                for c in 2..usize::from(ch) {
                                    data[base + c] = 32768;
                                }
                            }
                        }
                        stats_ref
                            .frames_rendered
                            .fetch_add(frames as u64, Ordering::Relaxed);
                        stats_ref.callbacks.fetch_add(1, Ordering::Relaxed);
                    },
                    err_cb,
                    None,
                )
            }
            other => {
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                return Err((format!("cpal: unsupported sample format {other:?}"), recovered));
            }
        };

        let stream = match build_res {
            Ok(s) => s,
            Err(e) => {
                let recovered = cb_slot
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or_else(|| Box::new(|_, _, _| {}));
                return Err((format!("cpal: build_output_stream failed: {e}"), recovered));
            }
        };

        if let Err(e) = stream.play() {
            drop(stream);
            let recovered = cb_slot
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or_else(|| Box::new(|_, _, _| {}));
            return Err((format!("cpal: stream.play failed: {e}"), recovered));
        }

        Ok(AudioOutputDevice {
            backend: AudioBackendKind::Cpal,
            sample_rate: sr,
            channels: ch,
            stop_flag,
            stats,
            thread: None,
            headless_cb: None,
            cpal_stream: Some(stream),
            #[cfg(windows)]
            wake_event: None,
        })
    }
}

#[cfg(not(feature = "cpal-output"))]
mod cpal_audio {
    use super::*;

    pub fn enumerate_output_devices_cpal() -> Vec<AudioEndpointInfo> {
        Vec::new()
    }

    pub fn try_start_cpal(
        _config: AudioDeviceConfig,
        cb: RenderCallback,
    ) -> Result<AudioOutputDevice, (String, RenderCallback)> {
        Err((
            "cpal-output feature of aether-audio is disabled".to_string(),
            cb,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acoustics::{AudioMixer, HrtfSpatializer, MixerBus};
    use crate::audio::{synth_sfx, AudioSource, SfxPreset};

    #[test]
    fn headless_null_renders_deterministically_with_audio_engine() {
        let engine = Arc::new(Mutex::new(AudioEngine::new(48_000)));
        {
            let mut guard = engine.lock().unwrap();
            let sfx = synth_sfx(SfxPreset::Chime, 48_000);
            guard.add_source(AudioSource::new(1, [2.0, 0.0, -1.0], sfx, 48_000));
        }

        let cfg = AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 256,
            prefer_headless: true,
        };
        let mut dev = AudioOutputDevice::open_engine(cfg, Arc::clone(&engine)).expect("open engine");
        assert_eq!(dev.backend(), AudioBackendKind::HeadlessNull);
        assert_eq!(dev.sample_rate(), 48_000);
        assert_eq!(dev.channels(), 2);

        let frames = dev.render_headless_frames(512);
        assert_eq!(frames.len(), 1024);
        let energy: f32 = frames.iter().map(|s| s * s).sum();
        assert!(energy > 0.01, "engine should render non-silent audio");
        assert!(frames.iter().all(|s| s.is_finite() && s.abs() <= 1.0));

        let stats = dev.stats();
        assert_eq!(stats.frames_rendered, 512);
        assert_eq!(stats.callbacks, 1);
        assert_eq!(stats.device_errors, 0);
    }

    #[test]
    fn open_mixer_drives_acoustics_and_mixer_cleanly() {
        let mixer = Arc::new(Mutex::new(AudioMixer::new()));
        let acoustics = Arc::new(Mutex::new(AcousticWorld::default()));
        let hrtf = HrtfSpatializer::new(48_000.0);

        let cfg = AudioDeviceConfig {
            prefer_headless: true,
            ..Default::default()
        };
        let mut dev = AudioOutputDevice::open_mixer(
            cfg,
            Arc::clone(&mixer),
            Arc::clone(&acoustics),
            move |m, _a, out, _sr, _ch| {
                m.set_bus_gain(MixerBus::Sfx, 0.8);
                let frames = out.len() / 2;
                let sfx = vec![0.5f32; frames];
                let silence = vec![0.0f32; frames];
                let mono = m.mix_frame(&sfx, &silence, &silence, &silence);
                let stereo = hrtf.spatialize_mono_to_stereo(&mono, 0.5, 1.0);
                out[..frames * 2].copy_from_slice(&stereo[..frames * 2]);
            },
        )
        .expect("open mixer");

        let out = dev.render_headless_frames(128);
        assert_eq!(out.len(), 256);
        assert!(out.iter().any(|&v| v.abs() > 0.01));
    }

    #[test]
    fn enumerate_output_devices_does_not_panic() {
        let endpoints = enumerate_output_devices();
        for ep in &endpoints {
            assert!(!ep.id.is_empty());
        }
    }

    #[test]
    fn live_device_open_render_and_clean_drop_probe() {
        let calls = Arc::new(AtomicU64::new(0));
        let calls_cb = Arc::clone(&calls);

        let cfg = AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: false,
        };
        let mut dev = AudioOutputDevice::open(cfg, move |out, sr, _ch| {
            let n = calls_cb.fetch_add(1, Ordering::Relaxed);
            for (i, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let t = (n * 480 + i as u64) as f32 / sr.max(8000) as f32;
                let s = (std::f32::consts::TAU * 440.0 * t).sin() * 0.01;
                frame[0] = s;
                frame[1] = s;
            }
        })
        .expect("AudioOutputDevice::open must always succeed via fallback");

        match dev.backend() {
            AudioBackendKind::HeadlessNull => {
                let buf = dev.render_headless_frames(256);
                assert_eq!(buf.len(), 512);
                assert!(calls.load(Ordering::Relaxed) >= 1);
            }
            AudioBackendKind::Wasapi | AudioBackendKind::WinMm | AudioBackendKind::Cpal => {
                std::thread::sleep(std::time::Duration::from_millis(80));
                let stats = dev.stats();
                assert!(
                    stats.frames_rendered > 0 || stats.callbacks > 0,
                    "live backend {:?} should render frames",
                    stats.backend
                );
            }
        }
        dev.stop();
    }

    #[test]
    fn extreme_audio_device_config_does_not_overflow_or_panic() {
        for cfg in [
            AudioDeviceConfig {
                sample_rate: u32::MAX,
                channels: u16::MAX,
                buffer_frames: u32::MAX,
                prefer_headless: false,
            },
            AudioDeviceConfig {
                sample_rate: 0,
                channels: 0,
                buffer_frames: 0,
                prefer_headless: false,
            },
        ] {
            let mut dev = AudioOutputDevice::open(cfg, |out, sr, ch| {
                assert!((8_000..=384_000).contains(&sr));
                assert!((1..=8).contains(&ch));
                out.fill(0.0);
            })
            .expect("extreme AudioDeviceConfig must open cleanly via clamping/fallback");
            assert!((8_000..=384_000).contains(&dev.sample_rate()));
            if dev.backend() == AudioBackendKind::HeadlessNull {
                let buf = dev.render_headless_frames(64);
                assert!(buf.iter().all(|v| v.is_finite()));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            dev.stop();
        }
    }

    #[cfg(windows)]
    #[test]
    fn winmm_direct_normal_playback_and_extreme_config_do_not_panic() {
        if !win_audio::has_wave_out_devices() {
            return;
        }
        let cfg = AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: false,
        };
        let mut dev = win_audio::try_start_winmm(
            cfg,
            Box::new(|out, _sr, _ch| {
                out.fill(0.0);
            }),
        )
        .unwrap_or_else(|(err, _)| panic!("WinMM should open when waveOutGetNumDevs() > 0: {err}"));
        assert_eq!(dev.backend(), AudioBackendKind::WinMm);
        std::thread::sleep(std::time::Duration::from_millis(80));
        let stats = dev.stats();
        assert!(
            stats.frames_rendered > 0 && stats.callbacks > 0,
            "WinMM should render audio frames cleanly: {stats:?}"
        );
        dev.stop();

        // Also ensure WinMM handles clamped u32::MAX without multiplication overflow panic.
        let extreme_cfg = AudioDeviceConfig {
            sample_rate: u32::MAX,
            channels: u16::MAX,
            buffer_frames: u32::MAX,
            prefer_headless: false,
        };
        if let Ok(mut extreme_dev) = win_audio::try_start_winmm(
            extreme_cfg,
            Box::new(|out, _sr, _ch| {
                out.fill(0.0);
            }),
        ) {
            assert!((8_000..=384_000).contains(&extreme_dev.sample_rate()));
            extreme_dev.stop();
        }
    }

    #[test]
    fn cpal_backend_open_and_headless_fallback_stop_cleanly() {
        let mut dev = AudioOutputDevice::open_cpal(
            AudioDeviceConfig {
                sample_rate: 48_000,
                channels: 2,
                buffer_frames: 480,
                prefer_headless: false,
            },
            |out, _sr, _ch| {
                out.fill(0.0);
            },
        )
        .expect("open_cpal must succeed via cpal or HeadlessNull");
        #[cfg(not(feature = "cpal-output"))]
        assert_eq!(dev.backend(), AudioBackendKind::HeadlessNull);
        assert!(matches!(
            dev.backend(),
            AudioBackendKind::Cpal | AudioBackendKind::HeadlessNull
        ));
        if dev.backend() == AudioBackendKind::HeadlessNull {
            let buf = dev.render_headless_frames(64);
            assert_eq!(buf.len(), 128);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(dev.stats().device_errors, 0);
        dev.stop();
    }
}
