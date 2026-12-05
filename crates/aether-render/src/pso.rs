//! Real `wgpu::PipelineCache` wiring plus pipeline-creation metrics.
//!
//! Every renderer pipeline is created through [`PsoDeviceExt`]. Devices opened by the renderer
//! are [`register`]ed; for them each creation is timed (split into "during startup" and "after
//! first frame", the latter being the hitch count) and, when the backend supports
//! `Features::PIPELINE_CACHE`, routed through one shared `PipelineCache` that is loaded from and
//! saved to disk via [`PsoDiskCache`].
//!
//! Disk files are wrapped in a small envelope (magic, adapter fingerprint, checksum). A blob
//! that is truncated, corrupt, or from a different adapter/driver is ignored, never an error.
//! `wgpu::util::pipeline_cache_key` only yields a key on Vulkan, so DX12 runs without a cache.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::asset_cook::{fnv1a_64, PsoDiskCache};

const MAGIC: &[u8; 8] = b"AEPSO001";
const ENVELOPE_LEN: usize = 24;

/// Count and timing of pipeline creations in one phase.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PipelineCreationStats {
    pub count: u32,
    pub total_ms: f64,
    pub max_ms: f64,
}

impl PipelineCreationStats {
    fn record(&mut self, ms: f64) {
        self.count += 1;
        self.total_ms += ms;
        if ms > self.max_ms {
            self.max_ms = ms;
        }
    }
}

/// Pipeline-creation metrics for one renderer device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PipelineMetrics {
    /// Created before the first frame finished (startup / warm-up).
    pub startup: PipelineCreationStats,
    /// Created after the first frame finished: each one is a potential hitch.
    pub after_first_frame: PipelineCreationStats,
    /// Created by the background pre-warm thread (not hitches: nothing waits for them).
    pub prewarm: PipelineCreationStats,
    pub first_frame_done: bool,
    /// A real `wgpu::PipelineCache` is attached to this device.
    pub cache_active: bool,
    /// Bytes of validated cache data handed to the driver at startup.
    pub cache_loaded_bytes: usize,
    /// Bytes written back to disk (0 until a save happens).
    pub cache_saved_bytes: usize,
}

impl PipelineMetrics {
    /// One-line JSON, e.g. for `--startup-timing` diagnostics.
    pub fn to_json(&self) -> String {
        let phase = |s: &PipelineCreationStats| {
            format!(
                "{{\"count\":{},\"total_ms\":{:.1},\"max_ms\":{:.1}}}",
                s.count, s.total_ms, s.max_ms
            )
        };
        format!(
            "{{\"pipeline_metrics\":{{\"startup\":{},\"after_first_frame\":{},\"prewarm\":{},\"cache_active\":{},\"cache_loaded_bytes\":{},\"cache_saved_bytes\":{}}}}}",
            phase(&self.startup),
            phase(&self.after_first_frame),
            phase(&self.prewarm),
            self.cache_active,
            self.cache_loaded_bytes,
            self.cache_saved_bytes
        )
    }
}

struct Entry {
    /// Keeps the device alive while registered so `key` cannot be reused.
    _device: wgpu::Device,
    cache: Option<wgpu::PipelineCache>,
    disk: Option<(PsoDiskCache, String)>,
    fingerprint: u64,
    last_saved_hash: Option<u64>,
    prewarm_claimed: bool,
    metrics: PipelineMetrics,
}

static REGISTRY: OnceLock<Mutex<HashMap<usize, Entry>>> = OnceLock::new();

fn registry() -> std::sync::MutexGuard<'static, HashMap<usize, Entry>> {
    REGISTRY
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Hash of everything that must match for a cached blob to be reusable.
pub fn adapter_fingerprint(info: &wgpu::AdapterInfo) -> u64 {
    let text = format!(
        "{:?}|{}|{}|{}|{}|{}|{}",
        info.backend,
        info.vendor,
        info.device,
        info.name,
        info.driver,
        info.driver_info,
        env!("CARGO_PKG_VERSION")
    );
    fnv1a_64(text.as_bytes())
}

/// Wrap a driver blob for disk: magic, adapter fingerprint, blob checksum, blob.
pub fn wrap_blob(fingerprint: u64, blob: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ENVELOPE_LEN + blob.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&fingerprint.to_le_bytes());
    out.extend_from_slice(&fnv1a_64(blob).to_le_bytes());
    out.extend_from_slice(blob);
    out
}

/// Validate a disk file; `None` for anything corrupt, truncated or from another adapter.
pub fn unwrap_blob(fingerprint: u64, file: &[u8]) -> Option<&[u8]> {
    if file.len() <= ENVELOPE_LEN || &file[..8] != MAGIC {
        return None;
    }
    let fp = u64::from_le_bytes(file[8..16].try_into().ok()?);
    let sum = u64::from_le_bytes(file[16..24].try_into().ok()?);
    let blob = &file[ENVELOPE_LEN..];
    (fp == fingerprint && sum == fnv1a_64(blob)).then_some(blob)
}

/// Cache directory: `AETHER_PSO_CACHE_DIR`, else the per-user local data dir.
pub fn default_cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AETHER_PSO_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("aether").join("pso-cache")
}

fn cache_disabled() -> bool {
    std::env::var("AETHER_PSO_CACHE").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

/// Process-unique identity of a live device: the address of its hal device.
///
/// `wgpu::Device` equality/hash is only the wgpu-core resource id, which is **not** unique across
/// separate `wgpu::Instance`s (two instances both hand out `DeviceId(0, 1)`), so using the handle
/// itself as a key made a foreign device pick up another instance's cache and panic in wgpu-core.
/// The hal device lives in a stable allocation for as long as any handle to the device exists.
fn device_key(device: &wgpu::Device) -> Option<usize> {
    fn addr<T>(r: &T) -> usize {
        std::ptr::from_ref(r) as usize
    }
    // SAFETY: the guard is only used to read the address and is dropped immediately.
    unsafe {
        #[cfg(any(windows, target_os = "linux", target_os = "android"))]
        if let Some(d) = device.as_hal::<wgpu::hal::api::Vulkan>() {
            return Some(addr(&*d));
        }
        #[cfg(windows)]
        if let Some(d) = device.as_hal::<wgpu::hal::api::Dx12>() {
            return Some(addr(&*d));
        }
    }
    None
}

/// Start tracking `device`: attach a pipeline cache (if supported) and begin metrics.
/// Idempotent. Pair with [`unregister`] (see [`DeviceGuard`]).
pub fn register(device: &wgpu::Device) {
    let Some(key) = device_key(device) else { return };
    if registry().contains_key(&key) {
        return;
    }
    let info = device.adapter_info();
    let fingerprint = adapter_fingerprint(&info);
    let mut entry = Entry {
        _device: device.clone(),
        cache: None,
        disk: None,
        fingerprint,
        last_saved_hash: None,
        prewarm_claimed: false,
        metrics: PipelineMetrics::default(),
    };
    if device.features().contains(wgpu::Features::PIPELINE_CACHE) && !cache_disabled() {
        if let Some(file_key) = wgpu::util::pipeline_cache_key(&info) {
            let disk = PsoDiskCache::new(default_cache_dir());
            let file = disk.load_blob(&file_key);
            let blob = file.as_deref().and_then(|f| unwrap_blob(fingerprint, f));
            entry.metrics.cache_loaded_bytes = blob.map_or(0, <[u8]>::len);
            entry.last_saved_hash = blob.map(fnv1a_64);
            // SAFETY: `data` is either `None` or a blob our envelope verified came from this
            // adapter/driver fingerprint with an intact checksum; wgpu additionally validates the
            // driver header and, with `fallback: true`, starts empty instead of failing.
            let cache = unsafe {
                device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("aether-pso-cache"),
                    data: blob,
                    fallback: true,
                })
            };
            entry.cache = Some(cache);
            entry.disk = Some((disk, file_key));
            entry.metrics.cache_active = true;
        }
    }
    registry().insert(key, entry);
}

/// Stop tracking `device`, saving its cache if it changed.
pub fn unregister(device: &wgpu::Device) {
    persist(device);
    if let Some(key) = device_key(device) {
        registry().remove(&key);
    }
}

/// Write the pipeline cache to disk if the driver produced new data. Never fails loudly.
pub fn persist(device: &wgpu::Device) {
    let Some(key) = device_key(device) else { return };
    let (cache, disk, fingerprint, last) = {
        let reg = registry();
        let Some(e) = reg.get(&key) else { return };
        let (Some(cache), Some(disk)) = (e.cache.clone(), e.disk.clone()) else {
            return;
        };
        (cache, disk, e.fingerprint, e.last_saved_hash)
    };
    let Some(bytes) = cache.get_data().filter(|b| !b.is_empty()) else {
        return;
    };
    let hash = fnv1a_64(&bytes);
    if last == Some(hash) {
        return;
    }
    if disk.0.save_blob(&disk.1, &wrap_blob(fingerprint, &bytes)).is_ok() {
        if let Some(e) = registry().get_mut(&key) {
            e.last_saved_hash = Some(hash);
            e.metrics.cache_saved_bytes = bytes.len();
        }
    }
}

/// Mark the end of the first frame: later creations count as hitches. Saves the cache once.
pub fn mark_first_frame(device: &wgpu::Device) {
    let Some(key) = device_key(device) else { return };
    {
        let mut reg = registry();
        let Some(e) = reg.get_mut(&key) else { return };
        if e.metrics.first_frame_done {
            return;
        }
        e.metrics.first_frame_done = true;
        crate::startup::set_pipeline_summary(
            e.metrics.startup.count,
            e.metrics.startup.total_ms,
            e.metrics.cache_active,
        );
    }
    persist(device);
}

/// True the first time it is called for a registered device: only one pre-warm per device.
pub fn claim_prewarm(device: &wgpu::Device) -> bool {
    let Some(key) = device_key(device) else { return false };
    match registry().get_mut(&key) {
        Some(e) if !e.prewarm_claimed => {
            e.prewarm_claimed = true;
            true
        }
        _ => false,
    }
}

/// Current metrics for a registered device.
pub fn metrics(device: &wgpu::Device) -> Option<PipelineMetrics> {
    let key = device_key(device)?;
    registry().get(&key).map(|e| e.metrics.clone())
}

fn cache_for(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    let key = device_key(device)?;
    registry().get(&key).and_then(|e| e.cache.clone())
}

thread_local! {
    static PREWARMING: Cell<bool> = const { Cell::new(false) };
}

/// Pipelines created while this guard lives (on this thread) are counted as pre-warm, not hitches.
pub struct PrewarmScope(());

impl PrewarmScope {
    pub fn enter() -> Self {
        PREWARMING.with(|p| p.set(true));
        Self(())
    }
}

impl Drop for PrewarmScope {
    fn drop(&mut self) {
        PREWARMING.with(|p| p.set(false));
    }
}

fn record(device: &wgpu::Device, started: Instant) {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let Some(key) = device_key(device) else { return };
    if let Some(e) = registry().get_mut(&key) {
        if PREWARMING.with(Cell::get) {
            e.metrics.prewarm.record(ms);
        } else if e.metrics.first_frame_done {
            e.metrics.after_first_frame.record(ms);
        } else {
            e.metrics.startup.record(ms);
        }
    }
}

/// Unregisters (and saves) the device when the owning renderer state drops.
pub struct DeviceGuard(pub wgpu::Device);

impl Drop for DeviceGuard {
    fn drop(&mut self) {
        unregister(&self.0);
    }
}

/// Pipeline creation routed through the shared cache and the metrics.
pub trait PsoDeviceExt {
    fn create_render_pipeline_cached(
        &self,
        desc: &wgpu::RenderPipelineDescriptor<'_>,
    ) -> wgpu::RenderPipeline;
    fn create_compute_pipeline_cached(
        &self,
        desc: &wgpu::ComputePipelineDescriptor<'_>,
    ) -> wgpu::ComputePipeline;
}

impl PsoDeviceExt for wgpu::Device {
    fn create_render_pipeline_cached(
        &self,
        desc: &wgpu::RenderPipelineDescriptor<'_>,
    ) -> wgpu::RenderPipeline {
        let cache = if desc.cache.is_none() { cache_for(self) } else { None };
        let started = Instant::now();
        let pipeline = if cache.is_some() {
            let mut d = desc.clone();
            d.cache = cache.as_ref();
            self.create_render_pipeline(&d)
        } else {
            self.create_render_pipeline(desc)
        };
        record(self, started);
        pipeline
    }

    fn create_compute_pipeline_cached(
        &self,
        desc: &wgpu::ComputePipelineDescriptor<'_>,
    ) -> wgpu::ComputePipeline {
        let cache = if desc.cache.is_none() { cache_for(self) } else { None };
        let started = Instant::now();
        let pipeline = if cache.is_some() {
            let mut d = desc.clone();
            d.cache = cache.as_ref();
            self.create_compute_pipeline(&d)
        } else {
            self.create_compute_pipeline(desc)
        };
        record(self, started);
        pipeline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_round_trips() {
        let blob = vec![7u8; 100];
        let file = wrap_blob(42, &blob);
        assert_eq!(unwrap_blob(42, &file), Some(blob.as_slice()));
    }

    #[test]
    fn corrupt_truncated_or_mismatched_blobs_are_ignored() {
        let blob = vec![9u8; 64];
        let file = wrap_blob(42, &blob);
        assert_eq!(unwrap_blob(43, &file), None, "other adapter");
        assert_eq!(unwrap_blob(42, &file[..10]), None, "truncated header");
        assert_eq!(unwrap_blob(42, &file[..file.len() - 1]), None, "truncated body");
        let mut flipped = file.clone();
        *flipped.last_mut().unwrap() ^= 0xFF;
        assert_eq!(unwrap_blob(42, &flipped), None, "bit flip");
        let mut bad_magic = file;
        bad_magic[0] ^= 1;
        assert_eq!(unwrap_blob(42, &bad_magic), None, "magic");
        assert_eq!(unwrap_blob(42, &[]), None, "empty");
        assert_eq!(unwrap_blob(42, b"not a cache at all, just text bytes"), None);
    }

    #[test]
    fn metrics_json_is_valid_single_line() {
        let m = PipelineMetrics::default();
        let json = m.to_json();
        assert!(!json.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(v["pipeline_metrics"]["after_first_frame"]["count"], 0);
    }

    #[test]
    fn stats_track_count_total_and_max() {
        let mut s = PipelineCreationStats::default();
        s.record(1.5);
        s.record(4.0);
        assert_eq!(s.count, 2);
        assert!((s.total_ms - 5.5).abs() < 1e-9);
        assert!((s.max_ms - 4.0).abs() < 1e-9);
    }
}
