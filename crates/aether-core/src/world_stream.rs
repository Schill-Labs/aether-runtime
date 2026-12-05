//! Asynchronous 1 km sector disk streaming, multi-player-group window union,
//! memory-budgeted cell loading, and global far-HLOD / landmark proxies visible at 7+ km.

use crate::forest::{scatter_cell_trees, ExclusionZone, ForestDeltaStore, TreeInstance, TreeSpeciesDef};
use crate::large_world::WorldPos;
use crate::open_terrain::{OpenTerrain, TerrainConfig, TerrainTile, MAX_TERRAIN_LAYERS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

const ACELL_MAGIC: &[u8; 4] = b"ACEL";
const ACELL_VERSION: u32 = 1;

/// Data-driven streaming parameters (cell size, window radius, memory budget, frame hitch budget).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamingConfig {
    pub cell_size_m: f64,
    /// Half-extent of the loaded square around each player group (`1` -> 3x3 cells).
    pub window_half_extent_cells: i32,
    /// Extra hysteresis ring before unloading a loaded cell (`1` -> unload outside 5x5).
    pub unload_margin_cells: i32,
    /// Soft memory budget per loaded cell in bytes (from data).
    pub memory_budget_bytes_per_cell: usize,
    /// Maximum main-thread cell integration time per frame in milliseconds (keeps hitches < 2 ms).
    pub max_integrate_ms_per_frame: f64,
    /// Maximum view distance for far HLOD proxies and tall landmarks (metres).
    pub hlod_max_distance_m: f64,
    /// Number of background disk-I/O worker threads.
    pub worker_threads: usize,
}

impl Default for StreamingConfig {
    fn default() -> Self {
        Self {
            cell_size_m: 1_000.0,
            window_half_extent_cells: 1,
            unload_margin_cells: 1,
            memory_budget_bytes_per_cell: 8 * 1024 * 1024, // 8 MiB
            max_integrate_ms_per_frame: 1.5,
            hlod_max_distance_m: 12_000.0,
            worker_threads: 2,
        }
    }
}

/// Tall landmark or merged low-detail cell proxy kept resident so distant features stay visible at 7+ km.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandmarkProxy {
    pub id: String,
    pub cell: (i32, i32),
    pub base_pos: WorldPos,
    pub radius_m: f32,
    pub height_m: f32,
    pub color: [f32; 3],
    pub visible_distance_m: f32,
}

/// Coarse per-cell HLOD summary (9x9 low-LOD heightfield + per-vertex colors/canopy + landmarks) loaded at world startup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellHlodProxy {
    pub cell: (i32, i32),
    pub min_height_m: f32,
    pub max_height_m: f32,
    pub mean_height_m: f32,
    pub mean_color: [f32; 3],
    /// Low-LOD heightfield grid resolution per axis (default 9 -> 9x9 = 81 vertices).
    #[serde(default)]
    pub hlod_grid_n: u32,
    /// Row-major `hlod_grid_n * hlod_grid_n` terrain heights (m) for contoured far-cell terrain meshes.
    #[serde(default)]
    pub hlod_heights: Vec<f32>,
    /// Row-major `hlod_grid_n * hlod_grid_n` RGB colors blending terrain layers + far forest canopy.
    #[serde(default)]
    pub hlod_colors: Vec<[f32; 3]>,
    pub landmarks: Vec<LandmarkProxy>,
}

/// Disk manifest describing an exported streamed open world.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldManifest {
    pub version: u32,
    pub name: String,
    pub seed: u64,
    pub terrain_config: TerrainConfig,
    pub streaming_config: StreamingConfig,
    pub forest_species: Vec<TreeSpeciesDef>,
    pub forest_cells: Vec<(i32, i32)>,
    pub exclusions: Vec<ExclusionZone>,
    pub hlod_proxies: Vec<CellHlodProxy>,
}

/// Binary on-disk representation of a single 1 km world sector (`.acell`).
pub fn encode_cell_binary(tile: &TerrainTile) -> Vec<u8> {
    let header_len = 4 + 4 + 4 + 4 + 4 + 4 + 4 + 4;
    let heights_len = tile.heights.len() * 4;
    let holes_len = tile.holes.len();
    let weights_len = tile.layer_weights.len() * MAX_TERRAIN_LAYERS;
    let mut buf = Vec::with_capacity(header_len + heights_len + holes_len + weights_len);
    buf.extend_from_slice(ACELL_MAGIC);
    buf.extend_from_slice(&ACELL_VERSION.to_le_bytes());
    buf.extend_from_slice(&tile.coord.0.to_le_bytes());
    buf.extend_from_slice(&tile.coord.1.to_le_bytes());
    buf.extend_from_slice(&tile.samples.to_le_bytes());
    buf.extend_from_slice(&(tile.heights.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(tile.holes.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(tile.layer_weights.len() as u32).to_le_bytes());
    for &h in &tile.heights {
        buf.extend_from_slice(&h.to_le_bytes());
    }
    buf.extend_from_slice(&tile.holes);
    for w in &tile.layer_weights {
        buf.extend_from_slice(w);
    }
    buf
}

/// Decode a binary `.acell` sector file with strict validation against corruption/truncation.
pub fn decode_cell_binary(bytes: &[u8]) -> Result<TerrainTile, String> {
    if bytes.len() < 32 {
        return Err(format!("corrupt .acell file: too short ({} bytes)", bytes.len()));
    }
    if &bytes[0..4] != ACELL_MAGIC {
        return Err("corrupt .acell file: invalid magic bytes".to_string());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != ACELL_VERSION {
        return Err(format!("unsupported .acell version {version}"));
    }
    let cx = i32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let cz = i32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let samples = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let h_count = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
    let hole_bytes = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
    let w_count = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;

    if samples < 5 || !(samples - 1).is_power_of_two() || samples > 1025 {
        return Err(format!("corrupt .acell file: invalid samples {samples}"));
    }
    let expected_samples = (samples as usize) * (samples as usize);
    let expected_hole_bytes = ((samples as usize - 1) * (samples as usize - 1)).div_ceil(8);
    if h_count != expected_samples || w_count != expected_samples || hole_bytes != expected_hole_bytes {
        return Err("corrupt .acell file: sample/hole/weight counts mismatch".to_string());
    }
    let expected_len = 32 + h_count * 4 + hole_bytes + w_count * MAX_TERRAIN_LAYERS;
    if bytes.len() != expected_len {
        return Err(format!(
            "corrupt .acell file: length {} != expected {expected_len}",
            bytes.len()
        ));
    }

    let mut pos = 32usize;
    let mut heights = Vec::with_capacity(h_count);
    for _ in 0..h_count {
        let v = f32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
        if !v.is_finite() {
            return Err("corrupt .acell file: non-finite height".to_string());
        }
        heights.push(v);
        pos += 4;
    }
    let holes = bytes[pos..pos + hole_bytes].to_vec();
    pos += hole_bytes;
    let mut layer_weights = Vec::with_capacity(w_count);
    for _ in 0..w_count {
        let mut w = [0u8; MAX_TERRAIN_LAYERS];
        w.copy_from_slice(&bytes[pos..pos + MAX_TERRAIN_LAYERS]);
        layer_weights.push(w);
        pos += MAX_TERRAIN_LAYERS;
    }
    Ok(TerrainTile {
        coord: (cx, cz),
        samples,
        heights,
        holes,
        layer_weights,
        version: 1,
    })
}

/// On-disk repository of 1 km `.acell` sector files + `world_manifest.json`.
#[derive(Clone, Debug)]
pub struct WorldDiskStore {
    pub root_dir: PathBuf,
}

impl WorldDiskStore {
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root_dir.join("world_manifest.json")
    }

    pub fn cell_path(&self, coord: (i32, i32)) -> PathBuf {
        self.root_dir
            .join("cells")
            .join(format!("cell_{}_{}.acell", coord.0, coord.1))
    }

    /// Export an entire `OpenTerrain` + forest rules + landmarks to 1 km `.acell` files on disk.
    #[allow(clippy::too_many_arguments)]
    pub fn export_world(
        &self,
        name: &str,
        seed: u64,
        terrain: &OpenTerrain,
        streaming_config: StreamingConfig,
        forest_species: Vec<TreeSpeciesDef>,
        forest_cells: Vec<(i32, i32)>,
        exclusions: Vec<ExclusionZone>,
        landmarks: Vec<LandmarkProxy>,
    ) -> Result<WorldManifest, String> {
        let cells_dir = self.root_dir.join("cells");
        fs::create_dir_all(&cells_dir).map_err(|e| format!("create cells dir: {e}"))?;

        let mut hlod_proxies = Vec::with_capacity(terrain.tiles.len());
        let palette = terrain.config.layer_palette_rgba();

        for (&coord, tile) in &terrain.tiles {
            let encoded = encode_cell_binary(tile);
            fs::write(self.cell_path(coord), &encoded)
                .map_err(|e| format!("write cell {coord:?}: {e}"))?;

            let mut min_h = f32::INFINITY;
            let mut max_h = f32::NEG_INFINITY;
            let mut sum_h = 0.0f64;
            for &h in &tile.heights {
                min_h = min_h.min(h);
                max_h = max_h.max(h);
                sum_h += f64::from(h);
            }
            let mean_h = (sum_h / tile.heights.len().max(1) as f64) as f32;

            // Approximate mean surface color for far HLOD proxy.
            let mut rgb = [0.0f64; 3];
            for w in &tile.layer_weights {
                for li in 0..MAX_TERRAIN_LAYERS {
                    let wf = f64::from(w[li]) / 255.0;
                    rgb[0] += wf * f64::from(palette[li][0]);
                    rgb[1] += wf * f64::from(palette[li][1]);
                    rgb[2] += wf * f64::from(palette[li][2]);
                }
            }
            let inv = 1.0 / tile.layer_weights.len().max(1) as f64;
            let cell_landmarks: Vec<LandmarkProxy> = landmarks
                .iter()
                .filter(|lm| lm.cell == coord)
                .cloned()
                .collect();

            // Sample a real 9x9 low-LOD heightfield + far forest canopy tint for contoured far terrain.
            let is_forested_cell = forest_cells.is_empty() || forest_cells.contains(&coord);
            let hlod_n: u32 = 9.min(tile.samples);
            let mut hlod_heights = Vec::with_capacity((hlod_n * hlod_n) as usize);
            let mut hlod_colors = Vec::with_capacity((hlod_n * hlod_n) as usize);
            for gz in 0..hlod_n {
                let iz = ((gz * (tile.samples - 1)) / (hlod_n - 1).max(1)).min(tile.samples - 1);
                for gx in 0..hlod_n {
                    let ix = ((gx * (tile.samples - 1)) / (hlod_n - 1).max(1)).min(tile.samples - 1);
                    let idx = tile.sample_idx(ix, iz);
                    let h = tile.heights[idx];
                    let w = tile.layer_weights[idx];
                    let mut c = [0.0f32; 3];
                    for li in 0..MAX_TERRAIN_LAYERS {
                        let wf = f32::from(w[li]) / 255.0;
                        c[0] += wf * palette[li][0];
                        c[1] += wf * palette[li][1];
                        c[2] += wf * palette[li][2];
                    }
                    // Blend far forest canopy layer on forested slopes (layers 1 & 2) so the horizon stays forested.
                    let forest_w = (f32::from(w[1]) + f32::from(w[2])) / 255.0;
                    let canopy = if is_forested_cell && (35.0..=620.0).contains(&h) && forest_w > 0.45 {
                        0.62f32
                    } else {
                        0.0f32
                    };
                    let canopy_rgb = [0.11f32, 0.27f32, 0.13f32];
                    let final_c = [
                        c[0] * (1.0 - canopy) + canopy_rgb[0] * canopy,
                        c[1] * (1.0 - canopy) + canopy_rgb[1] * canopy,
                        c[2] * (1.0 - canopy) + canopy_rgb[2] * canopy,
                    ];
                    hlod_heights.push(h + if canopy > 0.0 { 4.5 } else { 0.0 });
                    hlod_colors.push(final_c);
                }
            }

            hlod_proxies.push(CellHlodProxy {
                cell: coord,
                min_height_m: min_h,
                max_height_m: max_h,
                mean_height_m: mean_h,
                mean_color: [(rgb[0] * inv) as f32, (rgb[1] * inv) as f32, (rgb[2] * inv) as f32],
                hlod_grid_n: hlod_n,
                hlod_heights,
                hlod_colors,
                landmarks: cell_landmarks,
            });
        }

        let manifest = WorldManifest {
            version: ACELL_VERSION,
            name: name.to_string(),
            seed,
            terrain_config: terrain.config.clone(),
            streaming_config,
            forest_species,
            forest_cells,
            exclusions,
            hlod_proxies,
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| format!("serialize manifest: {e}"))?;
        fs::write(self.manifest_path(), manifest_bytes)
            .map_err(|e| format!("write manifest: {e}"))?;
        Ok(manifest)
    }

    pub fn load_manifest(&self) -> Result<WorldManifest, String> {
        let bytes = fs::read(self.manifest_path())
            .map_err(|e| format!("read world_manifest.json: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("parse world_manifest.json: {e}"))
    }

    pub fn read_cell(&self, coord: (i32, i32)) -> Result<(TerrainTile, f64, usize), String> {
        let t0 = Instant::now();
        let bytes = fs::read(self.cell_path(coord))
            .map_err(|e| format!("read cell {coord:?}: {e}"))?;
        let tile = decode_cell_binary(&bytes)?;
        let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((tile, load_ms, bytes.len()))
    }
}

/// Partition `trees` into 16 contiguous 4x4 spatial sub-cells (preserving ascending `local_idx`
/// inside each sub-cell for O(log N) delta lookup) and compute sub-cell centers.
pub fn partition_trees_4x4(
    coord: (i32, i32),
    tile_size_m: f64,
    trees: Vec<TreeInstance>,
) -> (Vec<TreeInstance>, [usize; 17], [WorldPos; 16]) {
    let ox = f64::from(coord.0) * tile_size_m;
    let oz = f64::from(coord.1) * tile_size_m;
    let sub = tile_size_m * 0.25;
    let mut centers = [WorldPos::ZERO; 16];
    for bz in 0..4usize {
        for bx in 0..4usize {
            centers[bz * 4 + bx] =
                WorldPos::new(ox + (bx as f64 + 0.5) * sub, 120.0, oz + (bz as f64 + 0.5) * sub);
        }
    }
    let mut buckets: [Vec<TreeInstance>; 16] = Default::default();
    for t in trees {
        let bx = (((t.pos.0[0] - ox) / sub).floor() as isize).clamp(0, 3) as usize;
        let bz = (((t.pos.0[2] - oz) / sub).floor() as isize).clamp(0, 3) as usize;
        buckets[bz * 4 + bx].push(t);
    }
    let total: usize = buckets.iter().map(Vec::len).sum();
    let mut flat = Vec::with_capacity(total);
    let mut offsets = [0usize; 17];
    for (b, mut bucket) in buckets.into_iter().enumerate() {
        bucket.sort_by_key(|t| t.id.local_idx);
        offsets[b] = flat.len();
        flat.extend(bucket);
    }
    offsets[16] = flat.len();
    (flat, offsets, centers)
}

/// One loaded 1 km sector in memory (terrain tile + worker-partitioned 4x4 tree index + metrics).
#[derive(Clone, Debug)]
pub struct LoadedSector {
    pub coord: (i32, i32),
    pub tile: TerrainTile,
    pub trees: Vec<TreeInstance>,
    /// Start/end ranges into `trees` for each of the 16 4x4 spatial sub-cells.
    pub subcell_offsets: [usize; 17],
    /// World-space centers of each of the 16 4x4 spatial sub-cells.
    pub subcell_centers: [WorldPos; 16],
    pub disk_load_ms: f64,
    pub scatter_ms: f64,
    pub disk_bytes: usize,
    pub memory_bytes: usize,
}

impl LoadedSector {
    /// Total RAM footprint including terrain tile, scattered trees, and 4x4 spatial index.
    pub fn compute_memory_bytes(tile: &TerrainTile, trees: &[TreeInstance]) -> usize {
        tile.memory_bytes()
            + std::mem::size_of_val(trees)
            + std::mem::size_of::<[usize; 17]>()
            + std::mem::size_of::<[WorldPos; 16]>()
    }
}

struct LoadRequest {
    coord: (i32, i32),
    sim_time_s: f64,
}

struct LoadResponse {
    coord: (i32, i32),
    result: Result<LoadedSector, String>,
}

/// Per-frame streaming telemetry returned by `AsyncWorldStreamer::update`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StreamStepStats {
    pub loaded_cells_count: usize,
    pub pending_requests: usize,
    pub ready_queue_len: usize,
    pub newly_integrated: Vec<(i32, i32)>,
    pub newly_unloaded: Vec<(i32, i32)>,
    pub integrate_ms: f64,
    pub max_integrate_ms_seen: f64,
    pub last_cell_disk_load_ms: f64,
    pub avg_cell_disk_load_ms: f64,
    pub total_memory_bytes: usize,
    pub max_cell_memory_bytes: usize,
    pub budget_exceeded_cells: usize,
}

/// Asynchronous multi-group 1 km sector streamer backed by a background disk-I/O worker thread.
pub struct AsyncWorldStreamer {
    pub store: WorldDiskStore,
    pub manifest: WorldManifest,
    pub loaded: BTreeMap<(i32, i32), LoadedSector>,
    pending: BTreeSet<(i32, i32)>,
    ready_queue: VecDeque<LoadedSector>,
    req_tx: Option<Sender<LoadRequest>>,
    resp_rx: Receiver<LoadResponse>,
    workers: Vec<JoinHandle<()>>,
    pub max_integrate_ms_seen: f64,
    disk_load_samples_ms: VecDeque<f64>,
    pub pinned_cells: BTreeSet<(i32, i32)>,
}

impl AsyncWorldStreamer {
    pub fn open(root_dir: impl Into<PathBuf>) -> Result<Self, String> {
        let store = WorldDiskStore::new(root_dir);
        let manifest = store.load_manifest()?;
        let (req_tx, req_rx) = mpsc::channel::<LoadRequest>();
        let (resp_tx, resp_rx) = mpsc::channel::<LoadResponse>();

        let shared_rx = std::sync::Arc::new(std::sync::Mutex::new(req_rx));
        let worker_count = manifest.streaming_config.worker_threads.clamp(1, 4);
        let mut workers = Vec::with_capacity(worker_count);

        for _ in 0..worker_count {
            let rx = std::sync::Arc::clone(&shared_rx);
            let tx = resp_tx.clone();
            let w_store = store.clone();
            let t_cfg = manifest.terrain_config.clone();
            let species = manifest.forest_species.clone();
            let forest_set: BTreeSet<(i32, i32)> = manifest.forest_cells.iter().copied().collect();
            let exclusions = manifest.exclusions.clone();
            let seed = manifest.seed;

            let handle = thread::spawn(move || {
                loop {
                    let req = {
                        let guard = match rx.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        match guard.recv() {
                            Ok(r) => r,
                            Err(_) => break,
                        }
                    };
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        w_store.read_cell(req.coord).map(|(tile, disk_load_ms, disk_bytes)| {
                            let t_sc = Instant::now();
                            let raw_trees = if forest_set.is_empty() || forest_set.contains(&req.coord) {
                                scatter_cell_trees(
                                    &tile,
                                    &t_cfg,
                                    &species,
                                    &exclusions,
                                    seed,
                                    None,
                                    req.sim_time_s,
                                )
                            } else {
                                Vec::new()
                            };
                            let (trees, subcell_offsets, subcell_centers) =
                                partition_trees_4x4(req.coord, t_cfg.tile_size_m, raw_trees);
                            let scatter_ms = t_sc.elapsed().as_secs_f64() * 1000.0;
                            let memory_bytes = LoadedSector::compute_memory_bytes(&tile, &trees);
                            LoadedSector {
                                coord: req.coord,
                                tile,
                                trees,
                                subcell_offsets,
                                subcell_centers,
                                disk_load_ms,
                                scatter_ms,
                                disk_bytes,
                                memory_bytes,
                            }
                        })
                    }))
                    .unwrap_or_else(|_| Err(format!("worker panicked loading cell {:?}", req.coord)));
                    if tx.send(LoadResponse { coord: req.coord, result: res }).is_err() {
                        break;
                    }
                }
            });
            workers.push(handle);
        }

        Ok(Self {
            store,
            manifest,
            loaded: BTreeMap::new(),
            pending: BTreeSet::new(),
            ready_queue: VecDeque::new(),
            req_tx: Some(req_tx),
            resp_rx,
            workers,
            max_integrate_ms_seen: 0.0,
            disk_load_samples_ms: VecDeque::with_capacity(256),
            pinned_cells: BTreeSet::new(),
        })
    }

    /// Compute the desired cell set for the union of `3x3` (or `2*half+1`) windows
    /// around every separated player group.
    pub fn desired_cells_for_groups(&self, focus_positions: &[WorldPos]) -> BTreeSet<(i32, i32)> {
        let half = self.manifest.streaming_config.window_half_extent_cells.max(0);
        let n_tiles = self.manifest.terrain_config.tiles_per_axis();
        let mut desired = self.pinned_cells.clone();
        for &pos in focus_positions {
            let c = self.manifest.terrain_config.coord_for_world(pos.0[0], pos.0[2]);
            for dz in -half..=half {
                for dx in -half..=half {
                    let nx = c.0 + dx;
                    let nz = c.1 + dz;
                    if nx >= 0 && nx < n_tiles && nz >= 0 && nz < n_tiles {
                        desired.insert((nx, nz));
                    }
                }
            }
        }
        desired
    }

    fn keep_cells_for_groups(&self, focus_positions: &[WorldPos]) -> BTreeSet<(i32, i32)> {
        let half = self.manifest.streaming_config.window_half_extent_cells.max(0)
            + self.manifest.streaming_config.unload_margin_cells.max(0);
        let n_tiles = self.manifest.terrain_config.tiles_per_axis();
        let mut keep = self.pinned_cells.clone();
        for &pos in focus_positions {
            let c = self.manifest.terrain_config.coord_for_world(pos.0[0], pos.0[2]);
            for dz in -half..=half {
                for dx in -half..=half {
                    let nx = c.0 + dx;
                    let nz = c.1 + dz;
                    if nx >= 0 && nx < n_tiles && nz >= 0 && nz < n_tiles {
                        keep.insert((nx, nz));
                    }
                }
            }
        }
        keep
    }

    /// Explicitly pin and load a cell synchronously (for editor/agent tools).
    pub fn force_load_cell(
        &mut self,
        coord: (i32, i32),
        deltas: Option<&ForestDeltaStore>,
        sim_time_s: f64,
    ) -> Result<&LoadedSector, String> {
        let n_tiles = self.manifest.terrain_config.tiles_per_axis();
        if coord.0 < 0 || coord.0 >= n_tiles || coord.1 < 0 || coord.1 >= n_tiles {
            return Err(format!(
                "cell {coord:?} out of bounds 0..{n_tiles}x0..{n_tiles}"
            ));
        }
        self.pinned_cells.insert(coord);
        if !self.loaded.contains_key(&coord) {
            let (tile, disk_load_ms, disk_bytes) = self.store.read_cell(coord)?;
            let forest_set: BTreeSet<(i32, i32)> =
                self.manifest.forest_cells.iter().copied().collect();
            let t_sc = Instant::now();
            let raw_trees = if forest_set.is_empty() || forest_set.contains(&coord) {
                scatter_cell_trees(
                    &tile,
                    &self.manifest.terrain_config,
                    &self.manifest.forest_species,
                    &self.manifest.exclusions,
                    self.manifest.seed,
                    deltas,
                    sim_time_s,
                )
            } else {
                Vec::new()
            };
            let (trees, subcell_offsets, subcell_centers) =
                partition_trees_4x4(coord, self.manifest.terrain_config.tile_size_m, raw_trees);
            let scatter_ms = t_sc.elapsed().as_secs_f64() * 1000.0;
            let memory_bytes = LoadedSector::compute_memory_bytes(&tile, &trees);
            self.push_disk_sample(disk_load_ms);
            self.loaded.insert(
                coord,
                LoadedSector {
                    coord,
                    tile,
                    trees,
                    subcell_offsets,
                    subcell_centers,
                    disk_load_ms,
                    scatter_ms,
                    disk_bytes,
                    memory_bytes,
                },
            );
        }
        Ok(self.loaded.get(&coord).expect("just inserted"))
    }

    fn push_disk_sample(&mut self, ms: f64) {
        if self.disk_load_samples_ms.len() >= 256 {
            self.disk_load_samples_ms.pop_front();
        }
        self.disk_load_samples_ms.push_back(ms);
    }

    /// Explicitly unpin and unload a cell (for editor/agent tools).
    /// Note: keeps `pending` intact so an already in-flight worker load is not duplicated;
    /// stale responses are discarded when received if the cell is no longer in `keep`.
    pub fn force_unload_cell(&mut self, coord: (i32, i32)) -> bool {
        self.pinned_cells.remove(&coord);
        self.loaded.remove(&coord).is_some()
    }

    /// Advance async streaming for 1..N separated player groups, bounding main-thread integration
    /// to `streaming_config.max_integrate_ms_per_frame` so frames stay hitch-free (< 2 ms).
    pub fn update(
        &mut self,
        focus_positions: &[WorldPos],
        deltas: Option<&ForestDeltaStore>,
        sim_time_s: f64,
    ) -> StreamStepStats {
        let t0 = Instant::now();
        let desired = self.desired_cells_for_groups(focus_positions);
        let keep = self.keep_cells_for_groups(focus_positions);

        // 1. Dispatch async load requests for desired cells not yet loaded or pending.
        if let Some(tx) = &self.req_tx {
            for &coord in &desired {
                if !self.loaded.contains_key(&coord)
                    && !self.pending.contains(&coord)
                    && tx.send(LoadRequest { coord, sim_time_s }).is_ok()
                {
                    self.pending.insert(coord);
                }
            }
        }

        // 2. Drain completed background loads into the ready queue without blocking.
        while let Ok(resp) = self.resp_rx.try_recv() {
            self.pending.remove(&resp.coord);
            if let Ok(sector) = resp.result {
                if keep.contains(&sector.coord) {
                    self.ready_queue.push_back(sector);
                }
            }
        }

        // 3. Integrate ready sectors within the per-frame time budget (<= max_integrate_ms_per_frame).
        let budget_ms = self.manifest.streaming_config.max_integrate_ms_per_frame.max(0.1);
        let mut newly_integrated = Vec::new();
        let mut last_disk_ms = 0.0f64;
        while let Some(mut sector) = self.ready_queue.pop_front() {
            if let Some(store) = deltas {
                // True O(deltas_in_cell * log N) fast path: touches ONLY trees with a sparse delta.
                let _ = store.apply_to_cell_instances(
                    sector.coord,
                    &mut sector.trees,
                    Some(&sector.subcell_offsets),
                    sim_time_s,
                );
            }
            let coord = sector.coord;
            last_disk_ms = sector.disk_load_ms;
            self.push_disk_sample(sector.disk_load_ms);
            self.loaded.insert(coord, sector);
            newly_integrated.push(coord);
            if t0.elapsed().as_secs_f64() * 1000.0 >= budget_ms {
                break;
            }
        }

        // 4. Unload cells outside the hysteresis keep window (at most 2 per frame to avoid drop spikes).
        let mut newly_unloaded = Vec::new();
        let to_unload: Vec<(i32, i32)> = self
            .loaded
            .keys()
            .copied()
            .filter(|c| !keep.contains(c))
            .take(2)
            .collect();
        for c in to_unload {
            self.loaded.remove(&c);
            newly_unloaded.push(c);
        }

        let integrate_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.max_integrate_ms_seen = self.max_integrate_ms_seen.max(integrate_ms);

        let budget_per_cell = self.manifest.streaming_config.memory_budget_bytes_per_cell;
        let mut total_mem = 0usize;
        let mut max_cell_mem = 0usize;
        let mut over_budget = 0usize;
        for s in self.loaded.values() {
            total_mem += s.memory_bytes;
            max_cell_mem = max_cell_mem.max(s.memory_bytes);
            if s.memory_bytes > budget_per_cell {
                over_budget += 1;
            }
        }
        let avg_disk_ms = if self.disk_load_samples_ms.is_empty() {
            0.0
        } else {
            self.disk_load_samples_ms.iter().sum::<f64>() / self.disk_load_samples_ms.len() as f64
        };

        StreamStepStats {
            loaded_cells_count: self.loaded.len(),
            pending_requests: self.pending.len(),
            ready_queue_len: self.ready_queue.len(),
            newly_integrated,
            newly_unloaded,
            integrate_ms,
            max_integrate_ms_seen: self.max_integrate_ms_seen,
            last_cell_disk_load_ms: last_disk_ms,
            avg_cell_disk_load_ms: avg_disk_ms,
            total_memory_bytes: total_mem,
            max_cell_memory_bytes: max_cell_mem,
            budget_exceeded_cells: over_budget,
        }
    }

    /// Return all visible landmarks from global HLOD proxies within `hlod_max_distance_m` of `camera`.
    pub fn visible_landmarks(&self, camera: WorldPos) -> Vec<&LandmarkProxy> {
        let max_d = self.manifest.streaming_config.hlod_max_distance_m;
        let mut out = Vec::new();
        for proxy in &self.manifest.hlod_proxies {
            for lm in &proxy.landmarks {
                let d = camera.horizontal_distance_m(lm.base_pos);
                if d <= f64::from(lm.visible_distance_m).min(max_d) {
                    out.push(lm);
                }
            }
        }
        out
    }

    /// Return far-cell HLOD proxies for cells NOT currently loaded, within `hlod_max_distance_m`.
    pub fn far_hlod_proxies(&self, camera: WorldPos) -> Vec<&CellHlodProxy> {
        let max_d = self.manifest.streaming_config.hlod_max_distance_m;
        let ts = self.manifest.terrain_config.tile_size_m;
        self.manifest
            .hlod_proxies
            .iter()
            .filter(|p| !self.loaded.contains_key(&p.cell))
            .filter(|p| {
                let cx = (f64::from(p.cell.0) + 0.5) * ts;
                let cz = (f64::from(p.cell.1) + 0.5) * ts;
                let dx = cx - camera.0[0];
                let dz = cz - camera.0[2];
                (dx * dx + dz * dz).sqrt() <= max_d
            })
            .collect()
    }
}

impl Drop for AsyncWorldStreamer {
    fn drop(&mut self) {
        self.req_tx.take();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_terrain::generate_test_world_heightmap_u16;

    #[test]
    fn async_disk_streaming_multi_group_and_7km_landmark_proxy() {
        let tmp = std::env::temp_dir().join(format!("aether_stream_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let t_cfg = TerrainConfig {
            world_size_m: 8_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            ..TerrainConfig::default()
        };
        let hm = generate_test_world_heightmap_u16(65, 65, 17, t_cfg.max_height_m);
        let terrain = OpenTerrain::from_heightmap_u16(&hm, 65, 65, t_cfg).unwrap();

        let mast = LandmarkProxy {
            id: "west_survey_mast".into(),
            cell: (1, 1),
            base_pos: WorldPos::new(1_700.0, f64::from(terrain.height_at(1_700.0, 1_250.0)), 1_250.0),
            radius_m: 18.0,
            height_m: 140.0,
            color: [0.75, 0.78, 0.82],
            visible_distance_m: 10_000.0,
        };

        let store = WorldDiskStore::new(&tmp);
        let mut sp = TreeSpeciesDef::default_conifer();
        sp.density_per_km2 = 4_000.0; // fast test scatter
        let manifest = store
            .export_world(
                "stream_unit_test",
                17,
                &terrain,
                StreamingConfig::default(),
                vec![sp],
                vec![(0, 0), (1, 0), (6, 6), (7, 7)],
                vec![],
                vec![mast],
            )
            .unwrap();
        assert_eq!(manifest.hlod_proxies.len(), 64);

        let mut streamer = AsyncWorldStreamer::open(&tmp).unwrap();

        // Two separated player groups at opposite corners of the 8x8 km world: (500, 500) and (7500, 7500).
        let groups = [
            WorldPos::new(500.0, 100.0, 500.0),
            WorldPos::new(7_500.0, 100.0, 7_500.0),
        ];
        let mut last_stats = StreamStepStats::default();
        for _ in 0..80 {
            last_stats = streamer.update(&groups, None, 0.0);
            if last_stats.loaded_cells_count == 8 && last_stats.pending_requests == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Corner 3x3 clipped to 0..8 is 2x2 = 4 cells per corner -> 8 cells total.
        assert_eq!(
            last_stats.loaded_cells_count, 8,
            "two separated corner groups must load union of 4+4=8 cells"
        );
        assert!(streamer.loaded.contains_key(&(0, 0)));
        assert!(streamer.loaded.contains_key(&(7, 7)));
        assert_eq!(last_stats.budget_exceeded_cells, 0);
        assert!(last_stats.avg_cell_disk_load_ms >= 0.0);
        assert!(
            last_stats.max_integrate_ms_seen < 5.0,
            "main-thread integration took {} ms",
            last_stats.max_integrate_ms_seen
        );

        // Off-centre survey mast at (1700, y, 1250) must stay visible from > 7 km away at (6800, y, 6400).
        let far_cam = WorldPos::new(6_800.0, 120.0, 6_400.0);
        let lms = streamer.visible_landmarks(far_cam);
        assert!(
            lms.iter().any(|lm| lm.id == "west_survey_mast"),
            "140 m survey mast must stay visible in HLOD table at > 7 km"
        );

        // Moving to a single group unloads the far corner cells.
        for _ in 0..20 {
            let _ = streamer.update(&[WorldPos::new(500.0, 100.0, 500.0)], None, 0.0);
        }
        assert!(!streamer.loaded.contains_key(&(7, 7)));

        drop(streamer);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn corrupt_acell_file_is_rejected() {
        assert!(decode_cell_binary(b"BAD!").is_err());
        assert!(decode_cell_binary(b"ACEL\x01\x00\x00\x00truncated").is_err());

        // Craft a valid-length .acell containing a NaN height and verify rejection.
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 9,
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg, 10.0).unwrap();
        let tile = terrain.tiles.get_mut(&(0, 0)).unwrap();
        tile.heights[0] = f32::NAN;
        let bad_bytes = encode_cell_binary(tile);
        assert!(
            decode_cell_binary(&bad_bytes).is_err(),
            "non-finite height inside .acell must be rejected"
        );
    }

    #[test]
    fn challenger_tight_memory_budget_flags_exceeded_cells() {
        let tmp = std::env::temp_dir().join(format!(
            "aether_stream_budget_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let t_cfg = TerrainConfig {
            world_size_m: 2_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            ..TerrainConfig::default()
        };
        let terrain = OpenTerrain::new_flat(t_cfg, 25.0).unwrap();
        let store = WorldDiskStore::new(&tmp);
        let tight = StreamingConfig {
            memory_budget_bytes_per_cell: 512, // intentionally smaller than a 33x33 tile
            ..StreamingConfig::default()
        };
        store
            .export_world("tight_budget", 7, &terrain, tight, vec![], vec![], vec![], vec![])
            .unwrap();
        let mut streamer = AsyncWorldStreamer::open(&tmp).unwrap();
        let _ = streamer.force_load_cell((0, 0), None, 0.0).unwrap();
        let stats = streamer.update(&[WorldPos::new(500.0, 25.0, 500.0)], None, 0.0);
        assert!(
            stats.budget_exceeded_cells >= 1,
            "tight 512 B budget must flag loaded sector as over-budget"
        );
        drop(streamer);
        let _ = fs::remove_dir_all(&tmp);
    }
}
