//! The editor viewport's shipped image: the scene is encoded in memory into what the pak would
//! hold and drawn by `aether_player`'s own runtime. Only the camera differs from the game.

use aether_host::shipped::{self, ShippedAssets};
use aether_host::UnifiedBridge;
use aether_player::pak_loader::{
    CookedHdrEnv, CookedMeshRecord, CookedTextureData, CookedVertex, LoadedPak,
};
use aether_player::scene_runtime::RuntimeState;
use aether_render::{
    compress_rgb_f32_to_bc6h_ufloat, compress_rgba_to_bc7_mode6, decode_bc6h_ufloat,
    decode_bc7_mode6, RenderCameraDef, RenderSceneSnapshot, Renderer,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Textures as they come back from block compression, by size and content. Compressing is by far
/// the slowest part of rebuilding the view, and adding one asset leaves the others unchanged.
#[derive(Default)]
pub struct TextureCache(HashMap<(u32, u32, u64), Arc<Vec<u8>>>);

impl TextureCache {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The decoded form of every texture, compressing the new ones side by side. Returns them in
    /// order with the number that had to be compressed, and forgets the ones no longer used.
    fn decoded(&mut self, textures: &[(u32, u32, &[u8])]) -> Result<Decoded, String> {
        if let Some(&(w, h, rgba)) = textures
            .iter()
            .find(|&&(w, h, rgba)| rgba.len() as u64 != u64::from(w) * u64::from(h) * 4)
        {
            return Err(format!(
                "a {w}x{h} texture holds {} bytes instead of {}",
                rgba.len(),
                u64::from(w) * u64::from(h) * 4
            ));
        }
        let keys: Vec<(u32, u32, u64)> = textures
            .iter()
            .map(|&(w, h, rgba)| (w, h, content_hash(rgba)))
            .collect();
        let mut fresh: HashMap<(u32, u32, u64), &[u8]> = HashMap::new();
        for (key, t) in keys.iter().zip(textures) {
            if !self.0.contains_key(key) {
                fresh.insert(*key, t.2);
            }
        }
        let compressed = fresh.len();
        let results = compress_all(fresh.into_iter().collect())?;
        for (key, rgba) in results {
            self.0.insert(key, Arc::new(rgba));
        }
        let used: HashSet<&(u32, u32, u64)> = keys.iter().collect();
        self.0.retain(|k, _| used.contains(k));
        Ok((keys.iter().map(|k| self.0[k].clone()).collect(), compressed))
    }
}

/// Threads used to compress `jobs` textures: no more than the machine has.
fn worker_count(jobs: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    jobs.min(cores)
}

/// Width, height and content hash of a texture.
type TextureKey = (u32, u32, u64);
/// The decoded textures asked for, and how many had to be compressed.
type Decoded = (Vec<Arc<Vec<u8>>>, usize);
type Compressed = Vec<(TextureKey, Vec<u8>)>;

/// Block compress and decode every texture on a bounded set of threads.
fn compress_all(jobs: Vec<(TextureKey, &[u8])>) -> Result<Compressed, String> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..worker_count(jobs.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    while let Some(&(key, rgba)) =
                        jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        let packed = compress_rgba_to_bc7_mode6(key.0, key.1, rgba);
                        done.push((key, decode_bc7_mode6(key.0, key.1, &packed)));
                    }
                    done
                })
            })
            .collect();
        let mut all = Vec::with_capacity(jobs.len());
        for worker in workers {
            all.extend(
                worker
                    .join()
                    .map_err(|_| "texture compression failed".to_string())?,
            );
        }
        Ok(all)
    })
}

fn content_hash(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

/// What the player would load from a pak cooked out of `assets`, including the loss from block
/// compression.
pub fn in_memory_pak(assets: &ShippedAssets) -> Result<LoadedPak, String> {
    build_pak(assets, &mut TextureCache::default())
}

fn build_pak(assets: &ShippedAssets, cache: &mut TextureCache) -> Result<LoadedPak, String> {
    let sources: Vec<(u32, u32, &[u8])> = assets
        .textures
        .iter()
        .map(|t| (t.width, t.height, t.rgba.as_slice()))
        .collect();
    let (decoded, _) = cache.decoded(&sources)?;
    let mut textures: Vec<CookedTextureData> = assets
        .textures
        .iter()
        .zip(decoded)
        .map(|(t, rgba)| CookedTextureData {
            name: t.name.clone(),
            width: t.width,
            height: t.height,
            rgba: rgba.to_vec(),
            srgb: t.name.contains("albedo") || t.name.contains("base_color"),
            compressed: None,
        })
        .collect();
    textures.sort_by(|a, b| a.name.cmp(&b.name));

    let (width, height, rgb) = &assets.environment;
    let packed = compress_rgb_f32_to_bc6h_ufloat(*width, *height, rgb);
    let flat = decode_bc6h_ufloat(*width, *height, &packed);
    let sky = CookedHdrEnv {
        width: *width,
        height: *height,
        rgb: flat
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p.map(|c| c.clamp(0.0, 65000.0)))
            .collect(),
    };

    let meshes = assets
        .meshes
        .iter()
        .map(|m| CookedMeshRecord {
            name: m.name.clone(),
            vertices: m
                .positions
                .iter()
                .zip(&m.normals)
                .map(|(p, n)| CookedVertex {
                    position: *p,
                    normal: *n,
                })
                .collect(),
            indices: m.indices.clone(),
            texcoords: m.texcoords.clone(),
            tangents: m.tangents.clone(),
            emission: m.emission,
        })
        .collect();

    Ok(LoadedPak {
        encrypted: false,
        version: aether_render::APAK_VERSION,
        entry_count: 0,
        scene: assets.scene.clone(),
        shader_bundle: Some(aether_host::editor::scene_shader_bundle(&assets.scene)?),
        meshes,
        textures,
        hdr_env: Some(sky),
        manifest: None,
        anim_assets: aether_core::anim_runtime::collect_anim_assets(&assets.scene, std::path::Path::new(".")).unwrap_or_default(),
        audio: Vec::new(),
    })
}

/// What one [`ShippedView::sync`] had to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShippedSync {
    /// Meshes, textures, sky or shaders were rebuilt.
    pub rebuilt_assets: bool,
    /// The scene was handed to the renderer again.
    pub synced_scene: bool,
}

/// Keeps a renderer showing the editor's scene the way the player would.
#[derive(Default)]
pub struct ShippedView {
    runtime: Option<RuntimeState>,
    pak: Option<LoadedPak>,
    textures: TextureCache,
    signature: u64,
    seen_revision: u64,
    dirty: bool,
    renderer_is_new: bool,
    snapshot_generation: u64,
    /// Entity to material, for the materials drawn through a node graph.
    graphed: BTreeMap<u64, u64>,
}

impl ShippedView {
    pub fn new() -> Self {
        Self {
            dirty: true,
            renderer_is_new: true,
            snapshot_generation: 1 << 32,
            ..Self::default()
        }
    }

    /// The scene changed in a way its revision may not show.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// The renderer was reopened, or something else drew with it, so it holds none of our state.
    pub fn renderer_changed(&mut self) {
        self.renderer_is_new = true;
        self.dirty = true;
    }

    pub fn sync(
        &mut self,
        bridge: &UnifiedBridge,
        renderer: &mut Renderer,
        camera: RenderCameraDef,
    ) -> Result<ShippedSync, String> {
        let mut done = ShippedSync::default();
        let revision = bridge.scene.revision();
        if !self.dirty && revision == self.seen_revision && self.runtime.is_some() {
            renderer.set_camera(camera.into());
            return Ok(done);
        }

        let signature = shipped::asset_signature(bridge);
        if self.runtime.is_none() || signature != self.signature {
            let pak = build_pak(&shipped::collect(bridge), &mut self.textures)?;
            self.runtime = Some(RuntimeState::from_loaded_pak(Some(&pak)));
            self.pak = Some(pak);
            self.signature = signature;
            self.renderer_is_new = true;
            done.rebuilt_assets = true;
        }
        let runtime = self.runtime.as_mut().ok_or("shipped runtime missing")?;
        runtime.replace_scene(shipped::scene_for_shipping(bridge));

        if self.renderer_is_new {
            for id in runtime.scene.entities.keys() {
                renderer.assign_entity_material_graph(id.0, None);
            }
            self.graphed.clear();
            if runtime.hdr_env.is_none() {
                let _ = renderer.set_hdr_environment(None);
            }
            runtime.clear_registered_mat_graphs();
            runtime.upload_static_resources(renderer, self.pak.as_ref());
            self.renderer_is_new = false;
        }

        let graphed: BTreeMap<u64, u64> = runtime
            .scene
            .entities
            .values()
            .filter_map(|e| {
                let material = e.material?;
                let def = runtime.scene.materials.get(&material)?;
                (!def.graph_nodes.is_empty()).then_some((e.id.0, material.0))
            })
            .collect();
        if graphed != self.graphed {
            for id in self.graphed.keys() {
                renderer.assign_entity_material_graph(*id, None);
            }
            // Only the player's own sync knows the handles of the graphs it registered.
            runtime.sync_to_renderer(renderer);
            self.graphed = graphed;
        } else {
            // The weather half of the player's sync, without sending the scene twice.
            let weather = &runtime.scene.weather;
            renderer.set_weather_state(aether_render::WeatherShaderState {
                time_sec: 0.0,
                rain_intensity: weather.rain_intensity,
                wetness: weather.surface_wetness,
                puddle_coverage: weather.puddle_level,
                snow_accumulation: weather.snow_coverage,
                snow_height_min: -1.0e5,
                wind_strength: weather.wind_speed,
                wind_direction: weather.wind_direction_xz,
                gust_strength: weather.gust_strength,
                ripple_scale: 1.0,
            });
        }

        let mut snapshot = runtime.build_render_snapshot();
        snapshot.camera = Some(camera);
        self.snapshot_generation += 1;
        stamp(&mut snapshot, signature, self.snapshot_generation);
        renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("shipped view sync failed: {e}"))?;
        self.seen_revision = revision;
        self.dirty = false;
        done.synced_scene = true;
        Ok(done)
    }
}

/// The player never edits, so it sends constant generations. The renderer only re-uploads what
/// carries a new one, so derive them from the content.
fn stamp(snapshot: &mut RenderSceneSnapshot, assets: u64, generation: u64) {
    snapshot.scene_generation = generation;
    let of_assets = |handle: u32| fnv(&handle.to_le_bytes(), assets);
    for m in &mut snapshot.meshes {
        m.generation = of_assets(m.handle.0);
    }
    for t in &mut snapshot.textures {
        t.generation = of_assets(t.handle.0);
    }
    for m in &mut snapshot.materials {
        m.generation = 1;
        m.generation = fnv(format!("{m:?}").as_bytes(), assets);
    }
    for e in &mut snapshot.entities {
        let mut h = assets;
        for column in &e.transform {
            for value in column {
                h = fnv(&value.to_bits().to_le_bytes(), h);
            }
        }
        h = fnv(&e.mesh.0.to_le_bytes(), h);
        h = fnv(&e.material.0.to_le_bytes(), h);
        e.generation = fnv(&[u8::from(e.visible), u8::from(e.cast_shadows)], h);
    }
}

#[cfg(test)]
mod tests {
    use super::TextureCache;

    /// Catches: a texture whose bytes disagree with its size reaching the compressor, which
    /// would panic, and many textures starting a thread each or losing results.
    #[test]
    fn bad_textures_are_errors_and_threads_are_bounded() {
        let mut cache = TextureCache::default();
        let short = vec![0u8; 16];
        assert!(cache.decoded(&[(8, 8, &short)]).is_err());
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        assert_eq!(super::worker_count(10_000), cores);
        assert_eq!(super::worker_count(1), 1);
        let images: Vec<Vec<u8>> = (0..100u8).map(|i| [i, i, i, 255].repeat(16)).collect();
        let sources: Vec<(u32, u32, &[u8])> = images.iter().map(|t| (4, 4, t.as_slice())).collect();
        let (out, n) = cache.decoded(&sources).unwrap();
        assert_eq!((out.len(), n), (100, 100));
        assert!(out[99][0].abs_diff(99) <= 2, "results out of order");
    }

    /// Catches: unchanged textures being compressed again, a changed one being served stale, and
    /// the cache keeping textures nothing uses.
    #[test]
    fn only_new_texture_contents_are_compressed() {
        let red: Vec<u8> = [200u8, 10, 10, 255].repeat(64);
        let blue: Vec<u8> = [10u8, 10, 200, 255].repeat(64);
        let mut cache = TextureCache::default();
        let (first, n) = cache.decoded(&[(8, 8, &red)]).unwrap();
        assert_eq!(n, 1);
        assert!(first[0][0] > 150 && first[0][2] < 60);
        let (both, n) = cache.decoded(&[(8, 8, &red), (8, 8, &blue)]).unwrap();
        assert_eq!(n, 1, "red was compressed twice");
        assert!(both[1][2] > 150 && both[1][0] < 60, "blue came back wrong");
        let (_, n) = cache.decoded(&[(8, 8, &blue)]).unwrap();
        assert_eq!((n, cache.len()), (0, 1));
    }
}
