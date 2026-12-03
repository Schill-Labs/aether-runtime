//! Debounced `notify` filesystem watcher for `< 1s` asset and WGSL shader hot-reload (`P06`).

use crate::asset_import::{
    decode_audio_file, decode_image_file, import_asset, is_audio_extension, ImportOptions,
    ImportedScene,
};
use crate::unified_bridge::{ImportedAudioRecord, UnifiedBridge};
use aether_core::asset_meta::{AssetId, AssetRegistry, ASSET_META_EXT};
use aether_render::{Renderer, TemporalInstance};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const DEFAULT_DEBOUNCE_MS: u64 = 110;

/// Tracks watched directories, debounced `notify` events, and live asset/WGSL reloads.
pub struct HotReloadManager {
    watcher: Option<RecommendedWatcher>,
    rx: mpsc::Receiver<(Instant, notify::Result<Event>)>,
    watched_paths: Vec<PathBuf>,
    watched_keys: BTreeSet<String>,
    pending: HashMap<PathBuf, Instant>,
    debounce_window: Duration,
    pub reload_count: u64,
    pub shader_reload_count: u64,
    pub last_error: Option<String>,
    pub reloaded_ids: Vec<String>,
    pub reloaded_paths: Vec<String>,
}

impl Default for HotReloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl HotReloadManager {
    pub fn new() -> Self {
        Self::with_debounce(Duration::from_millis(DEFAULT_DEBOUNCE_MS))
    }

    pub fn with_debounce(debounce_window: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut init_err = None;
        let watcher = match notify::recommended_watcher(move |res| {
            let _ = tx.send((Instant::now(), res));
        }) {
            Ok(w) => Some(w),
            Err(e) => {
                init_err = Some(format!("failed to initialize notify watcher: {e}"));
                None
            }
        };
        Self {
            watcher,
            rx,
            watched_paths: Vec::new(),
            watched_keys: BTreeSet::new(),
            pending: HashMap::new(),
            debounce_window,
            reload_count: 0,
            shader_reload_count: 0,
            last_error: init_err,
            reloaded_ids: Vec::new(),
            reloaded_paths: Vec::new(),
        }
    }

    pub fn watched_paths(&self) -> &[PathBuf] {
        &self.watched_paths
    }

    /// Add a directory (or parent directory of a file) to the recursive `notify` watcher.
    pub fn watch(&mut self, path: &Path) -> Result<PathBuf, String> {
        let target_dir = if path.is_file() {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        } else {
            path.to_path_buf()
        };
        if !target_dir.exists() {
            return Err(format!(
                "watch path does not exist: {}",
                target_dir.display()
            ));
        }
        let canonical = fs::canonicalize(&target_dir).unwrap_or_else(|_| target_dir.clone());
        let key = normalize_watch_key(&canonical);
        if self.watched_keys.contains(&key) {
            return Ok(canonical);
        }
        let watcher = self.watcher.as_mut().ok_or_else(|| {
            self.last_error
                .clone()
                .unwrap_or_else(|| "notify watcher unavailable".to_string())
        })?;
        watcher
            .watch(&canonical, RecursiveMode::Recursive)
            .map_err(|e| format!("watch '{}': {e}", canonical.display()))?;
        self.watched_keys.insert(key);
        self.watched_paths.push(canonical.clone());
        Ok(canonical)
    }

    /// Best-effort watch without failing the caller (used during asset import).
    pub fn watch_best_effort(&mut self, path: &Path) {
        if let Err(err) = self.watch(path) {
            self.last_error = Some(err);
        }
    }

    /// Drain pending `notify` events, coalesce bursts within `debounce_window`,
    /// and dispatch asset / WGSL shader reloads. Returns number of reloads processed.
    pub fn poll_events(
        &mut self,
        unified: &mut UnifiedBridge,
        renderer: &mut Renderer,
        imported_scene: &mut Option<Arc<(ImportedScene, Vec<TemporalInstance>)>>,
        imported_audio: &mut HashMap<String, ImportedAudioRecord>,
        audio_engine: &mut aether_core::AudioEngine,
    ) -> usize {
        let now = Instant::now();
        while let Ok((arrived_at, ev_res)) = self.rx.try_recv() {
            match ev_res {
                Ok(ev) => {
                    if matches!(ev.kind, EventKind::Access(_)) {
                        continue;
                    }
                    for p in ev.paths {
                        let norm = canonical_or_raw(&p);
                        self.pending
                            .entry(norm)
                            .and_modify(|prev| {
                                if arrived_at > *prev {
                                    *prev = arrived_at;
                                }
                            })
                            .or_insert(arrived_at);
                    }
                }
                Err(err) => {
                    self.last_error = Some(format!("notify watcher error: {err}"));
                }
            }
        }

        let ready_paths: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, &ts)| now.saturating_duration_since(ts) >= self.debounce_window)
            .map(|(p, _)| p.clone())
            .collect();

        let mut processed = 0usize;
        for path in ready_paths {
            self.pending.remove(&path);
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();

            if name.ends_with(ASSET_META_EXT) {
                if path.is_file() {
                    if let (Some(asset_path), Ok(meta)) = (
                        AssetRegistry::asset_path_from_sidecar(&path),
                        AssetRegistry::validate_meta_file(&path),
                    ) {
                        let id_str = meta.asset_id.to_string();
                        unified.register_asset_meta(&asset_path, meta);
                        push_unique_bounded(&mut self.reloaded_ids, id_str, 128);
                    }
                }
                continue;
            }

            if !path.is_file() {
                continue;
            }

            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();

            if ext == "wgsl" {
                match fs::read_to_string(&path) {
                    Ok(wgsl_source) => match renderer.reload_wgsl_shader(&path, &wgsl_source) {
                        Ok(_outcome) => {
                            self.shader_reload_count += 1;
                            self.reload_count += 1;
                            self.last_error = None;
                            push_unique_bounded(
                                &mut self.reloaded_paths,
                                path.display().to_string(),
                                128,
                            );
                            processed += 1;
                        }
                        Err(err) => {
                            self.last_error = Some(err);
                        }
                    },
                    Err(e) => {
                        self.last_error =
                            Some(format!("read WGSL '{}': {e}", path.display()));
                    }
                }
                continue;
            }

            let Some(kind) = classify_asset_kind(&ext) else {
                continue;
            };

            // Update or create `.aether.meta` preserving `asset_id` when possible.
            let mut asset_id: Option<AssetId> = unified.resolve_asset_id_for_path(&path);
            let sidecar = AssetRegistry::sidecar_path(&path);
            if sidecar.is_file() || asset_id.is_some() {
                match AssetRegistry::load_or_create_meta(&path, kind, None) {
                    Ok(meta) => {
                        asset_id = Some(meta.asset_id);
                        push_unique_bounded(
                            &mut self.reloaded_ids,
                            meta.asset_id.to_string(),
                            128,
                        );
                        unified.register_asset_meta(&path, meta);
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                }
            }

            match kind {
                "mesh" => match import_asset(&path, &ImportOptions::default()) {
                    Ok(scene) => {
                        unified.hot_reload_imported_scene(asset_id, &path, &scene, renderer);
                        let should_replace_active = imported_scene.as_deref().is_some_and(|(cur, _)| {
                            let cur_p = Path::new(&cur.source_path);
                            normalize_watch_key(cur_p) == normalize_watch_key(&path)
                                || asset_id.is_some_and(|aid| {
                                    unified.asset_registry.get_path(aid).is_some_and(|rp| {
                                        normalize_watch_key(rp) == normalize_watch_key(&path)
                                    })
                                })
                        });
                        if should_replace_active {
                            let (_, _, instances) = scene.gpu_materials();
                            *imported_scene = Some(Arc::new((scene, instances)));
                        }
                        self.reload_count += 1;
                        self.last_error = None;
                        push_unique_bounded(
                            &mut self.reloaded_paths,
                            path.display().to_string(),
                            128,
                        );
                        processed += 1;
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                },
                "texture" => match decode_image_file(&path) {
                    Ok(img) => {
                        unified.hot_reload_texture_asset(
                            asset_id,
                            &path,
                            img.width,
                            img.height,
                            &img.rgba,
                        );
                        self.reload_count += 1;
                        self.last_error = None;
                        push_unique_bounded(
                            &mut self.reloaded_paths,
                            path.display().to_string(),
                            128,
                        );
                        processed += 1;
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                },
                "audio" => match decode_audio_file(&path) {
                    Ok((mut asset, raw_bytes)) => {
                        let norm_path = normalize_watch_key(&path);
                        let mut updated_key = None;
                        for (k, rec) in imported_audio.iter_mut() {
                            if normalize_watch_key(Path::new(&rec.asset.source_path)) == norm_path {
                                asset.name = k.clone();
                                rec.asset = asset.clone();
                                rec.raw_bytes = raw_bytes.clone();
                                updated_key = Some(k.clone());
                                break;
                            }
                        }
                        if updated_key.is_none() {
                            let key = asset.name.clone();
                            imported_audio.insert(
                                key,
                                ImportedAudioRecord {
                                    asset: asset.clone(),
                                    raw_bytes,
                                    pos: [0.0, 0.0, 0.0],
                                    gain: 1.0,
                                },
                            );
                        }
                        let mono = asset.mono_samples();
                        let next_id = audio_engine
                            .sources()
                            .iter()
                            .map(|s| s.id)
                            .max()
                            .unwrap_or(0)
                            .saturating_add(1);
                        audio_engine.add_source(aether_core::AudioSource::new(
                            next_id,
                            [0.0, 0.0, 0.0],
                            mono,
                            asset.sample_rate,
                        ));
                        self.reload_count += 1;
                        self.last_error = None;
                        push_unique_bounded(
                            &mut self.reloaded_paths,
                            path.display().to_string(),
                            128,
                        );
                        processed += 1;
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                    }
                },
                _ => {}
            }
        }

        processed
    }

    pub fn status_json(&self) -> Value {
        json!({
            "ok": true,
            "watching": !self.watched_paths.is_empty(),
            "watched_paths": self.watched_paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "reload_count": self.reload_count,
            "shader_reload_count": self.shader_reload_count,
            "pending_events": self.pending.len(),
            "debounce_ms": self.debounce_window.as_millis() as u64,
            "reloaded_ids": self.reloaded_ids,
            "reloaded_paths": self.reloaded_paths,
            "last_error": self.last_error,
        })
    }
}

fn classify_asset_kind(ext: &str) -> Option<&'static str> {
    if is_audio_extension(ext) {
        return Some("audio");
    }
    match ext {
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "usd" | "usda" | "usdc" => Some("mesh"),
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "webp" | "exr" | "ktx2" | "basis" => {
            Some("texture")
        }
        _ => None,
    }
}

fn canonical_or_raw(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn normalize_watch_key(p: &Path) -> String {
    let abs = canonical_or_raw(p);
    let s = abs.to_string_lossy();
    #[cfg(windows)]
    {
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        stripped.replace('/', "\\").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s.into_owned()
    }
}

fn push_unique_bounded(vec: &mut Vec<String>, item: String, max_len: usize) {
    if !vec.iter().any(|x| x == &item) {
        if vec.len() >= max_len {
            vec.remove(0);
        }
        vec.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let base = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir());
            let dir = base
                .join("hot_reload_unit_tests")
                .join(format!("{label}_{}_{}", std::process::id(), id));
            fs::create_dir_all(&dir).expect("create test dir");
            Self { path: dir }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn debounces_burst_wgsl_edits_and_preserves_pipeline_on_invalid_shader() {
        let dir = TestDir::new("wgsl_burst");
        let wgsl = dir.path.join("custom_tint.wgsl");
        fs::write(
            &wgsl,
            "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }\n",
        )
        .unwrap();

        let mut mgr = HotReloadManager::with_debounce(Duration::from_millis(90));
        mgr.watch(&dir.path).unwrap();

        let mut bridge = UnifiedBridge::new(Default::default());
        let mut renderer = Renderer::stub(64, 64);
        let mut imported_scene = None;
        let mut imported_audio = HashMap::new();
        let mut audio_engine = aether_core::AudioEngine::new(48_000);

        // Drain any initial watch events
        std::thread::sleep(Duration::from_millis(120));
        mgr.poll_events(
            &mut bridge,
            &mut renderer,
            &mut imported_scene,
            &mut imported_audio,
            &mut audio_engine,
        );
        let before_shader = mgr.shader_reload_count;

        // Rapid burst of 5 valid edits 15ms apart
        for i in 1..=5 {
            fs::write(
                &wgsl,
                format!(
                    "@fragment fn fs_main() -> @location(0) vec4<f32> {{ return vec4<f32>(0.{i}, 1.0, 0.0, 1.0); }}\n"
                ),
            )
            .unwrap();
            std::thread::sleep(Duration::from_millis(15));
            mgr.poll_events(
                &mut bridge,
                &mut renderer,
                &mut imported_scene,
                &mut imported_audio,
                &mut audio_engine,
            );
        }
        std::thread::sleep(Duration::from_millis(160));
        mgr.poll_events(
            &mut bridge,
            &mut renderer,
            &mut imported_scene,
            &mut imported_audio,
            &mut audio_engine,
        );
        let delta = mgr.shader_reload_count - before_shader;
        assert!((1..=3).contains(&delta), "expected coalesced reload, got delta={delta}");
        assert!(mgr.last_error.is_none(), "err={:?}", mgr.last_error);

        // Invalid WGSL sets last_error without incrementing shader_reload_count
        let count_before_err = mgr.shader_reload_count;
        fs::write(&wgsl, "fn broken_syntax( -> ???").unwrap();
        std::thread::sleep(Duration::from_millis(160));
        mgr.poll_events(
            &mut bridge,
            &mut renderer,
            &mut imported_scene,
            &mut imported_audio,
            &mut audio_engine,
        );
        assert_eq!(mgr.shader_reload_count, count_before_err);
        assert!(mgr.last_error.is_some());
    }
}
