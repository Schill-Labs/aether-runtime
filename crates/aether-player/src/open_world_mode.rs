//! Streamed 8x8 km open-world interactive mode & honest 1080p Vulkan proof harness for `aether-player`.
//!
//! Keeps `scene_runtime.rs` untouched (owned by `ag/oneworld`).

use crate::cli::CliConfig;
use aether_core::bench_support::{sample_gpu_contention, FrameStats};
use aether_core::forest::{
    ExclusionKind, ExclusionZone, ForestDeltaStore, TreeSpeciesDef, TreeStage,
};
use aether_core::large_world::{camera_relative_view_proj, world_to_camera_relative, WorldPos};
use aether_core::open_terrain::{
    generate_test_world_heightmap_u16, OpenTerrain, SplineKind, TerrainConfig, TerrainSpline,
};
use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::world_stream::{
    AsyncWorldStreamer, LandmarkProxy, StreamingConfig, WorldDiskStore,
};
use aether_render::open_world_render::{
    bin_forest_instances_camera_relative, build_landmarks_and_hlod_camera_relative,
    OpenWorldFrameData, OpenWorldRenderConfig, TerrainVertexGpu, TreeInstanceGpu,
};
use aether_render::{preferred_instance_descriptor, RenderBackend, Renderer};
use glam::{DVec3, Vec3};
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SHOWCASE_CLEARING_X: f64 = 4_750.0;
const SHOWCASE_CLEARING_Z: f64 = 5_220.0;
const SHOWCASE_CLEARING_R: f32 = 18.0;

const SPLINE_CLEARING_X: f64 = 4_400.0;
const SPLINE_CLEARING_Z: f64 = 5_440.0;
const SPLINE_CLEARING_R: f32 = 72.0;

/// Ensure the neutral 8x8 km (64 sectors of 1 km²) test world exists on disk at `world_dir`.
/// Generated through the 16-bit heightmap import path with a dense forest region (100k+ trees/km²),
/// a carved river spline, a graded road spline, a cave hole, and a 165 m wide-profile survey pylon.
pub fn ensure_test_world_on_disk(world_dir: &Path) -> Result<(), String> {
    let store = WorldDiskStore::new(world_dir);
    if store.manifest_path().is_file() {
        return Ok(());
    }

    let t_cfg = TerrainConfig {
        world_size_m: 8_000.0,
        tile_size_m: 1_000.0,
        samples_per_tile: 65,
        min_height_m: 0.0,
        max_height_m: 1_500.0,
        ..TerrainConfig::default()
    };

    // 1. Generate 16-bit heightmap and import through the real 16-bit heightmap path.
    let hm = generate_test_world_heightmap_u16(257, 257, 2026_1204, t_cfg.max_height_m);
    let mut terrain = OpenTerrain::from_heightmap_u16(&hm, 257, 257, t_cfg)?;

    // 2. Paint forest soil across the 3x3 forest region (cells 3..=5, 4..=6) so 100k+ trees/km² thrive.
    for cz in 4..=6 {
        for cx in 3..=5 {
            let x = f64::from(cx) * 1_000.0 + 500.0;
            let z = f64::from(cz) * 1_000.0 + 500.0;
            let _ = terrain.paint_layer(x, z, 680.0, 1, 0.9);
        }
    }

    // 3. Carve & paint a river spline winding through sectors (3,5) -> (5,5), passing near (4400, 5405).
    terrain.apply_spline(TerrainSpline {
        id: "valley_river".into(),
        kind: SplineKind::River,
        points: vec![
            [3_100.0, 0.0, 5_180.0],
            [3_800.0, 0.0, 5_360.0],
            [4_400.0, 0.0, 5_405.0],
            [5_100.0, 0.0, 5_520.0],
            [5_900.0, 0.0, 5_460.0],
        ],
        width_m: 28.0,
        bank_width_m: 18.0,
        depth_m: 6.5,
        paint_layer: 7, // river_channel
        flatten_strength: 1.0,
    })?;

    // 4. Grade & paint a road spline running parallel to the river near (4400, 5475).
    terrain.apply_spline(TerrainSpline {
        id: "highland_road".into(),
        kind: SplineKind::Road,
        points: vec![
            [3_150.0, 0.0, 5_640.0],
            [3_850.0, 0.0, 5_520.0],
            [4_400.0, 0.0, 5_475.0],
            [5_150.0, 0.0, 5_620.0],
            [5_850.0, 0.0, 5_580.0],
        ],
        width_m: 18.0,
        bank_width_m: 10.0,
        depth_m: 0.0,
        paint_layer: 6, // road_asphalt
        flatten_strength: 0.95,
    })?;

    // 5. Punch a tunnel/cave hole at (4_600, 5_650) for runtime physics fall-through proof.
    let _ = terrain.set_hole_circle(4_600.0, 5_650.0, 38.0, true)?;

    // 6. Place an off-centre neutral 165 m wide-profile twin-pillar survey pylon in cell (1, 1) at (1700, y, 1250).
    let pylon_y = terrain.height_at(1_700.0, 1_250.0);
    let pylon = LandmarkProxy {
        id: "west_survey_pylon".into(),
        cell: (1, 1),
        base_pos: WorldPos::new(1_700.0, f64::from(pylon_y), 1_250.0),
        radius_m: 44.0,
        height_m: 165.0,
        color: [0.88, 0.90, 0.94],
        visible_distance_m: 11_000.0,
    };

    // Forest region: 9 sectors (3..=5, 4..=6) with 118,000 trees/km² target density (>100k/km² after exclusions).
    let mut sp = TreeSpeciesDef::default_conifer();
    sp.density_per_km2 = 118_000.0;
    sp.max_slope_deg = 42.0;
    sp.allowed_layers_mask = (1 << 1) | (1 << 2) | (1 << 0);
    let mut forest_cells = Vec::new();
    for cz in 4..=6 {
        for cx in 3..=5 {
            forest_cells.push((cx, cz));
        }
    }

    // Two small neutral clearings so the spline intersection and single-tree stump/regrow vantage
    // have unobstructed sightlines while keeping sector (4,5) well above 100,000 trees.
    let exclusions = vec![
        ExclusionZone {
            id: "spline_overlook_clearing".into(),
            center: WorldPos::new(SPLINE_CLEARING_X, 0.0, SPLINE_CLEARING_Z),
            radius_m: SPLINE_CLEARING_R,
            kind: ExclusionKind::Clearing,
        },
        ExclusionZone {
            id: "meadow_clearing".into(),
            center: WorldPos::new(SHOWCASE_CLEARING_X, 0.0, SHOWCASE_CLEARING_Z),
            radius_m: SHOWCASE_CLEARING_R,
            kind: ExclusionKind::Clearing,
        },
    ];

    let s_cfg = StreamingConfig {
        cell_size_m: 1_000.0,
        window_half_extent_cells: 1,
        unload_margin_cells: 1,
        memory_budget_bytes_per_cell: 12 * 1024 * 1024,
        max_integrate_ms_per_frame: 1.5,
        hlod_max_distance_m: 12_000.0,
        worker_threads: 2,
    };

    store.export_world(
        "neutral_8km_open_world",
        2026_1204,
        &terrain,
        s_cfg,
        vec![sp],
        forest_cells,
        exclusions,
        vec![pylon],
    )?;
    Ok(())
}

/// Minimal zero-dependency RGB8 PNG encoder (PNG Sub filter + RFC 1951 fixed-Huffman RLE deflate).
fn write_rgba_png(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if (c & 1) != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn push_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(ctype);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    struct BitWriter {
        out: Vec<u8>,
        acc: u32,
        nbits: u32,
    }
    impl BitWriter {
        fn write_lsb(&mut self, val: u32, bits: u32) {
            self.acc |= val << self.nbits;
            self.nbits += bits;
            while self.nbits >= 8 {
                self.out.push((self.acc & 0xff) as u8);
                self.acc >>= 8;
                self.nbits -= 8;
            }
        }
        fn write_msb(&mut self, val: u32, bits: u32) {
            let mut rev = 0u32;
            for i in 0..bits {
                if ((val >> (bits - 1 - i)) & 1) != 0 {
                    rev |= 1 << i;
                }
            }
            self.write_lsb(rev, bits);
        }
        fn finish(mut self) -> Vec<u8> {
            if self.nbits > 0 {
                self.out.push((self.acc & 0xff) as u8);
            }
            self.out
        }
    }

    let w = width as usize;
    let h = height as usize;
    let rgb_stride = w * 3;
    let mut raw = Vec::with_capacity((rgb_stride + 1) * h);
    for y in 0..h {
        raw.push(1);
        let mut prev = [0u8; 3];
        for x in 0..w {
            let i = (y * w + x) * 4;
            let cur = [rgba[i], rgba[i + 1], rgba[i + 2]];
            raw.push(cur[0].wrapping_sub(prev[0]));
            raw.push(cur[1].wrapping_sub(prev[1]));
            raw.push(cur[2].wrapping_sub(prev[2]));
            prev = cur;
        }
    }

    let mut bw = BitWriter {
        out: Vec::with_capacity(raw.len() / 2 + 64),
        acc: 0,
        nbits: 0,
    };
    bw.out.push(0x78);
    bw.out.push(0x01);
    bw.write_lsb(0b011, 3);

    let mut idx = 0usize;
    while idx < raw.len() {
        let mut best_len = 0usize;
        let mut best_dist = 1usize;
        for dist in [1usize, 3usize] {
            if idx >= dist {
                let mut mlen = 0usize;
                while mlen < 10 && idx + mlen < raw.len() && raw[idx + mlen] == raw[idx + mlen - dist]
                {
                    mlen += 1;
                }
                if mlen >= 3 && mlen > best_len {
                    best_len = mlen;
                    best_dist = dist;
                }
            }
        }
        if best_len >= 3 {
            let len_code = (best_len - 3 + 1) as u32;
            bw.write_msb(len_code, 7);
            bw.write_msb((best_dist - 1) as u32, 5);
            idx += best_len;
        } else {
            let b = u32::from(raw[idx]);
            if b <= 143 {
                bw.write_msb(0b0011_0000 + b, 8);
            } else {
                bw.write_msb(0b1_1001_0000 + (b - 144), 9);
            }
            idx += 1;
        }
    }
    bw.write_msb(0, 7);
    let mut zlib = bw.finish();

    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("create png dir: {e}"))?;
    }
    fs::write(path, &png).map_err(|e| format!("write png: {e}"))
}

fn utc_date_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if m <= 2 { y + 1 } else { y };
    format!("{yr:04}-{m:02}-{d:02}")
}

fn sanitize_cli_arg(arg: &str) -> String {
    // Strip absolute drive/user prefixes so evidence never contains local user paths.
    let norm = arg.replace('\\', "/");
    if let Some(pos) = norm.rfind("/aether-player") {
        return norm[pos + 1..].to_string();
    }
    if norm.contains(":/") {
        if let Some(pos) = norm.rfind('/') {
            return norm[pos + 1..].to_string();
        }
    }
    norm
}

fn git_info() -> (String, bool) {
    let commit = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let dirty = Command::new("git")
        .args(["status", "--porcelain", "-uno"])
        .output()
        .ok()
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(true);
    (commit, dirty)
}

/// Project a world-space point into `(px_x, px_y)` screen coordinates using the exact
/// camera-relative `view_proj` matrix. Returns `None` if behind the camera.
fn project_world_point(
    pt: WorldPos,
    camera_world: WorldPos,
    forward: DVec3,
    fovy_deg: f32,
    aspect: f32,
    width: u32,
    height: u32,
) -> Option<(i32, i32)> {
    let vp = camera_relative_view_proj(forward, DVec3::Y, fovy_deg, aspect, 0.25, 14_000.0);
    let rel = world_to_camera_relative(pt, camera_world);
    let clip = vp * rel.extend(1.0);
    if clip.w <= 0.05 || !clip.is_finite() {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.z < 0.0 || ndc.z > 1.0 {
        return None;
    }
    let sx = ((ndc.x * 0.5 + 0.5) * width as f32).round() as i32;
    let sy = ((0.5 - ndc.y * 0.5) * height as f32).round() as i32;
    Some((sx, sy))
}

/// Project an axis-aligned 3D world-space bounding box into a clamped screen-space pixel rect
/// `[x0, y0, x1, y1]` (inclusive-exclusive).
#[allow(clippy::too_many_arguments)]
fn project_world_aabb(
    min_w: WorldPos,
    max_w: WorldPos,
    camera_world: WorldPos,
    forward: DVec3,
    fovy_deg: f32,
    aspect: f32,
    width: u32,
    height: u32,
) -> Option<[u32; 4]> {
    let xs = [min_w.0[0], max_w.0[0]];
    let ys = [min_w.0[1], max_w.0[1]];
    let zs = [min_w.0[2], max_w.0[2]];
    let mut x0 = i32::MAX;
    let mut y0 = i32::MAX;
    let mut x1 = i32::MIN;
    let mut y1 = i32::MIN;
    let mut any = false;
    for &x in &xs {
        for &y in &ys {
            for &z in &zs {
                if let Some((sx, sy)) = project_world_point(
                    WorldPos::new(x, y, z),
                    camera_world,
                    forward,
                    fovy_deg,
                    aspect,
                    width,
                    height,
                ) {
                    x0 = x0.min(sx);
                    y0 = y0.min(sy);
                    x1 = x1.max(sx);
                    y1 = y1.max(sy);
                    any = true;
                }
            }
        }
    }
    if !any {
        return None;
    }
    let cx0 = x0.clamp(0, width as i32) as u32;
    let cy0 = y0.clamp(0, height as i32) as u32;
    let cx1 = (x1 + 1).clamp(0, width as i32) as u32;
    let cy1 = (y1 + 1).clamp(0, height as i32) as u32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }
    Some([cx0, cy0, cx1, cy1])
}

/// In-progress incremental frame rebuild spread across multiple frames (`<= budget_ms` per frame)
/// so origin rebases and cell border crossings never hitch whole-frame timing.
struct PendingFrameBuild {
    origin_world: WorldPos,
    forward: DVec3,
    fovy_deg: f32,
    aspect: f32,
    render_cfg: OpenWorldRenderConfig,
    pending_buckets: VecDeque<((i32, i32), usize)>,
    lod0: Vec<TreeInstanceGpu>,
    lod1: Vec<TreeInstanceGpu>,
    impostors: Vec<TreeInstanceGpu>,
    stumps: Vec<TreeInstanceGpu>,
    saplings: Vec<TreeInstanceGpu>,
    terrain_verts: Vec<TerrainVertexGpu>,
    terrain_indices: Vec<u32>,
    terrain_built: bool,
    landmark_verts: Vec<aether_render::open_world_render::LandmarkVertexGpu>,
    landmark_indices: Vec<u32>,
    landmarks_built: bool,
}

impl PendingFrameBuild {
    fn start(
        streamer: &AsyncWorldStreamer,
        origin_world: WorldPos,
        forward: DVec3,
        fovy_deg: f32,
        aspect: f32,
        render_cfg: OpenWorldRenderConfig,
    ) -> Self {
        let max_d = f64::from(render_cfg.max_impostor_distance_m) + 200.0;
        let mut buckets: Vec<(f64, (i32, i32), usize)> = Vec::with_capacity(144);
        for (&coord, sec) in &streamer.loaded {
            for b in 0..16 {
                if sec.subcell_offsets[b] == sec.subcell_offsets[b + 1] {
                    continue;
                }
                let dist = origin_world.horizontal_distance_m(sec.subcell_centers[b]);
                if dist <= max_d {
                    buckets.push((dist, coord, b));
                }
            }
        }
        buckets.sort_by(|a, b| a.0.total_cmp(&b.0));
        let pending_buckets = buckets.into_iter().map(|(_, c, b)| (c, b)).collect();
        Self {
            origin_world,
            forward,
            fovy_deg,
            aspect,
            render_cfg,
            pending_buckets,
            lod0: Vec::with_capacity(2048),
            lod1: Vec::with_capacity(8192),
            impostors: Vec::with_capacity(65536),
            stumps: Vec::with_capacity(128),
            saplings: Vec::with_capacity(128),
            terrain_verts: Vec::new(),
            terrain_indices: Vec::new(),
            terrain_built: false,
            landmark_verts: Vec::new(),
            landmark_indices: Vec::new(),
            landmarks_built: false,
        }
    }

    /// Advance this incremental build by at most `budget_ms` on the current frame.
    /// Returns `Some(OpenWorldFrameData)` when finished.
    fn step(
        &mut self,
        streamer: &AsyncWorldStreamer,
        time_s: f32,
        budget_ms: f64,
    ) -> Option<OpenWorldFrameData> {
        let t0 = Instant::now();
        if !self.terrain_built {
            let mut loaded_terrain = OpenTerrain {
                config: streamer.manifest.terrain_config.clone(),
                tiles: streamer
                    .loaded
                    .iter()
                    .map(|(&c, s)| (c, s.tile.clone()))
                    .collect(),
                splines: Vec::new(),
            };
            let (raw_t_verts, t_indices, _) = loaded_terrain.build_lod_mesh_camera_relative(
                self.origin_world,
                streamer.manifest.streaming_config.hlod_max_distance_m,
            );
            loaded_terrain.tiles.clear();
            self.terrain_verts = raw_t_verts.into_iter().map(Into::into).collect();
            self.terrain_indices = t_indices;
            self.terrain_built = true;
            if t0.elapsed().as_secs_f64() * 1000.0 >= budget_ms {
                return None;
            }
        }

        if !self.landmarks_built {
            let landmarks = streamer.visible_landmarks(self.origin_world);
            let far_proxies = streamer.far_hlod_proxies(self.origin_world);
            let (lm_v, lm_i) = build_landmarks_and_hlod_camera_relative(
                &landmarks,
                &far_proxies,
                streamer.manifest.terrain_config.tile_size_m,
                self.origin_world,
            );
            self.landmark_verts = lm_v;
            self.landmark_indices = lm_i;
            self.landmarks_built = true;
            if t0.elapsed().as_secs_f64() * 1000.0 >= budget_ms {
                return None;
            }
        }

        while let Some((coord, b)) = self.pending_buckets.pop_front() {
            if let Some(sec) = streamer.loaded.get(&coord) {
                let s0 = sec.subcell_offsets[b];
                let s1 = sec.subcell_offsets[b + 1];
                if s0 < s1 {
                    let _ = bin_forest_instances_camera_relative(
                        &sec.trees[s0..s1],
                        &streamer.manifest.forest_species,
                        self.origin_world,
                        self.forward,
                        self.fovy_deg,
                        self.aspect,
                        &self.render_cfg,
                        &mut self.lod0,
                        &mut self.lod1,
                        &mut self.impostors,
                        &mut self.stumps,
                        &mut self.saplings,
                    );
                }
            }
            if t0.elapsed().as_secs_f64() * 1000.0 >= budget_ms {
                break;
            }
        }

        if self.pending_buckets.is_empty() {
            Some(OpenWorldFrameData {
                config: self.render_cfg,
                camera_world: self.origin_world,
                forward: self.forward,
                up: DVec3::Y,
                fovy_deg: self.fovy_deg,
                znear: 0.25,
                zfar: 14_000.0,
                time_s,
                wind_dir_xz: [0.82, 0.57],
                wind_speed_mps: 8.0,
                light_dir: [0.42, 0.78, 0.46],
                light_color: [1.0, 0.96, 0.90],
                light_intensity: 3.1,
                aerial_haze_scale: 0.00010,
                sky_horizon_color: [0.56, 0.67, 0.80],
                layer_palette: streamer.manifest.terrain_config.layer_palette_rgba(),
                terrain_verts: std::mem::take(&mut self.terrain_verts),
                terrain_indices: std::mem::take(&mut self.terrain_indices),
                forest_lod0: std::mem::take(&mut self.lod0),
                forest_lod1: std::mem::take(&mut self.lod1),
                forest_impostors: std::mem::take(&mut self.impostors),
                forest_stumps: std::mem::take(&mut self.stumps),
                forest_saplings: std::mem::take(&mut self.saplings),
                landmark_verts: std::mem::take(&mut self.landmark_verts),
                landmark_indices: std::mem::take(&mut self.landmark_indices),
            })
        } else {
            None
        }
    }
}

/// Build an immediate full `OpenWorldFrameData` (used for static showcase captures & startup).
#[allow(clippy::too_many_arguments)]
fn build_frame_immediate(
    streamer: &AsyncWorldStreamer,
    camera_world: WorldPos,
    forward: DVec3,
    fovy_deg: f32,
    aspect: f32,
    time_s: f32,
    include_landmarks: bool,
    render_cfg: OpenWorldRenderConfig,
) -> (OpenWorldFrameData, usize) {
    let mut loaded_terrain = OpenTerrain {
        config: streamer.manifest.terrain_config.clone(),
        tiles: streamer
            .loaded
            .iter()
            .map(|(&c, s)| (c, s.tile.clone()))
            .collect(),
        splines: Vec::new(),
    };
    let (raw_t_verts, t_indices, _) = loaded_terrain.build_lod_mesh_camera_relative(
        camera_world,
        streamer.manifest.streaming_config.hlod_max_distance_m,
    );
    loaded_terrain.tiles.clear();
    let t_verts: Vec<TerrainVertexGpu> = raw_t_verts.into_iter().map(Into::into).collect();

    let mut lod0: Vec<TreeInstanceGpu> = Vec::with_capacity(4096);
    let mut lod1: Vec<TreeInstanceGpu> = Vec::with_capacity(8192);
    let mut impostors: Vec<TreeInstanceGpu> = Vec::with_capacity(65536);
    let mut stumps: Vec<TreeInstanceGpu> = Vec::with_capacity(256);
    let mut saplings: Vec<TreeInstanceGpu> = Vec::with_capacity(256);

    let max_d = f64::from(render_cfg.max_impostor_distance_m) + 200.0;
    let mut total_resident_trees = 0usize;
    let mut visible_buckets: Vec<(f64, (i32, i32), usize)> = Vec::with_capacity(144);
    for (&coord, sec) in &streamer.loaded {
        total_resident_trees += sec.trees.len();
        for b in 0..16 {
            if sec.subcell_offsets[b] == sec.subcell_offsets[b + 1] {
                continue;
            }
            let dist = camera_world.horizontal_distance_m(sec.subcell_centers[b]);
            if dist <= max_d {
                visible_buckets.push((dist, coord, b));
            }
        }
    }
    visible_buckets.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, coord, b) in visible_buckets {
        let sec = &streamer.loaded[&coord];
        let s0 = sec.subcell_offsets[b];
        let s1 = sec.subcell_offsets[b + 1];
        let _ = bin_forest_instances_camera_relative(
            &sec.trees[s0..s1],
            &streamer.manifest.forest_species,
            camera_world,
            forward,
            fovy_deg,
            aspect,
            &render_cfg,
            &mut lod0,
            &mut lod1,
            &mut impostors,
            &mut stumps,
            &mut saplings,
        );
    }

    let landmarks = if include_landmarks {
        streamer.visible_landmarks(camera_world)
    } else {
        Vec::new()
    };
    let far_proxies = streamer.far_hlod_proxies(camera_world);
    let (lm_verts, lm_indices) = build_landmarks_and_hlod_camera_relative(
        &landmarks,
        &far_proxies,
        streamer.manifest.terrain_config.tile_size_m,
        camera_world,
    );

    let frame = OpenWorldFrameData {
        config: render_cfg,
        camera_world,
        forward,
        up: DVec3::Y,
        fovy_deg,
        znear: 0.25,
        zfar: 14_000.0,
        time_s,
        wind_dir_xz: [0.82, 0.57],
        wind_speed_mps: 8.0,
        light_dir: [0.42, 0.78, 0.46],
        light_color: [1.0, 0.96, 0.90],
        light_intensity: 3.1,
        aerial_haze_scale: 0.00010,
        sky_horizon_color: [0.56, 0.67, 0.80],
        layer_palette: streamer.manifest.terrain_config.layer_palette_rgba(),
        terrain_verts: t_verts,
        terrain_indices: t_indices,
        forest_lod0: lod0,
        forest_lod1: lod1,
        forest_impostors: impostors,
        forest_stumps: stumps,
        forest_saplings: saplings,
        landmark_verts: lm_verts,
        landmark_indices: lm_indices,
    };
    (frame, total_resident_trees)
}

/// Unified open-world player runtime: owns the ONE `ParryPhysicsWorld` (synced dynamically with
/// streamed terrain heightfield tiles), async sector streamer, sparse forest deltas, player
/// fly/walk state, and incremental GPU frame builder.
pub struct OpenWorldRuntime {
    pub streamer: AsyncWorldStreamer,
    pub deltas: ForestDeltaStore,
    pub physics: ParryPhysicsWorld,
    physics_origin: WorldPos,
    physics_tile_bodies: BTreeMap<(i32, i32), u32>,
    player_body_id: Option<u32>,
    pub player_pos: WorldPos,
    pub yaw: f32,
    pub pitch: f32,
    pub fly_mode: bool,
    pub sim_time_s: f64,
    walk_accum_s: f32,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub active_render_origin: WorldPos,
    #[cfg_attr(not(windows), allow(dead_code))]
    pending_build: Option<PendingFrameBuild>,
    pub render_cfg: OpenWorldRenderConfig,
}

impl OpenWorldRuntime {
    pub fn open(world_dir: &Path, start_pos: WorldPos) -> Result<Self, String> {
        let streamer = AsyncWorldStreamer::open(world_dir)?;
        let physics_origin = WorldPos::new(
            (start_pos.0[0] / 1_000.0).floor() * 1_000.0,
            0.0,
            (start_pos.0[2] / 1_000.0).floor() * 1_000.0,
        );
        Ok(Self {
            streamer,
            deltas: ForestDeltaStore::new(),
            physics: ParryPhysicsWorld::default(),
            physics_origin,
            physics_tile_bodies: BTreeMap::new(),
            player_body_id: None,
            player_pos: start_pos,
            yaw: 0.0,
            pitch: -0.15,
            fly_mode: true,
            sim_time_s: 0.0,
            walk_accum_s: 0.0,
            active_render_origin: start_pos,
            pending_build: None,
            render_cfg: OpenWorldRenderConfig::default(),
        })
    }

    pub fn forward_vec(&self) -> DVec3 {
        let cp = f64::from(self.pitch.cos());
        DVec3::new(
            f64::from(self.yaw.sin()) * cp,
            f64::from(self.pitch.sin()),
            -f64::from(self.yaw.cos()) * cp,
        )
        .normalize()
    }

    /// Sample exact terrain height at `(x, z)` from loaded sectors.
    pub fn loaded_height_at(&self, x: f64, z: f64) -> Option<f32> {
        let ts = self.streamer.manifest.terrain_config.tile_size_m;
        let coord = self.streamer.manifest.terrain_config.coord_for_world(x, z);
        let sec = self.streamer.loaded.get(&coord)?;
        let (ox, oz) = self.streamer.manifest.terrain_config.tile_origin_world(coord);
        let u = ((x - ox) / ts).clamp(0.0, 1.0);
        let v = ((z - oz) / ts).clamp(0.0, 1.0);
        Some(sec.tile.height_at_uv(u, v))
    }

    /// Sync streamed terrain tiles around `player_pos` into the ONE runtime `ParryPhysicsWorld`,
    /// removing unloaded tiles and rebasing physics origin if the player moved > 1,500 m.
    pub fn sync_physics_heightfields(&mut self) -> Result<(), String> {
        if self.player_pos.horizontal_distance_m(self.physics_origin) > 1_500.0 {
            self.physics = ParryPhysicsWorld::default();
            self.physics_tile_bodies.clear();
            self.player_body_id = None;
            self.physics_origin = WorldPos::new(
                (self.player_pos.0[0] / 1_000.0).floor() * 1_000.0,
                0.0,
                (self.player_pos.0[2] / 1_000.0).floor() * 1_000.0,
            );
        }

        // Remove physics heightfields for unloaded sectors.
        let unloaded: Vec<(i32, i32)> = self
            .physics_tile_bodies
            .keys()
            .copied()
            .filter(|c| !self.streamer.loaded.contains_key(c))
            .collect();
        for c in unloaded {
            if let Some(body_id) = self.physics_tile_bodies.remove(&c) {
                self.physics.remove_body(body_id);
            }
        }

        // Add heightfields for newly loaded sectors within 1 cell of the player.
        let p_coord = self
            .streamer
            .manifest
            .terrain_config
            .coord_for_world(self.player_pos.0[0], self.player_pos.0[2]);
        let mut to_add = Vec::new();
        for (&coord, sec) in &self.streamer.loaded {
            if (coord.0 - p_coord.0).abs() <= 1
                && (coord.1 - p_coord.1).abs() <= 1
                && !self.physics_tile_bodies.contains_key(&coord)
            {
                to_add.push((coord, sec.tile.clone()));
            }
        }
        if !to_add.is_empty() {
            let mut tmp_terrain = OpenTerrain {
                config: self.streamer.manifest.terrain_config.clone(),
                tiles: to_add.iter().cloned().collect(),
                splines: Vec::new(),
            };
            for (coord, _) in to_add {
                let body_id = tmp_terrain.sync_tile_to_parry(
                    coord,
                    self.physics_origin,
                    &mut self.physics,
                )?;
                self.physics_tile_bodies.insert(coord, body_id);
            }
            tmp_terrain.tiles.clear();
        }
        Ok(())
    }

    /// Spawn or reposition the player's dynamic physics walker body in the ONE runtime `ParryPhysicsWorld`.
    pub fn place_walker_at(&mut self, world_pos: WorldPos) -> Result<u32, String> {
        self.player_pos = world_pos;
        self.sync_physics_heightfields()?;
        if let Some(old_id) = self.player_body_id.take() {
            self.physics.remove_body(old_id);
        }
        let local = world_to_camera_relative(world_pos, self.physics_origin);
        let id = self.physics.spawn_sphere(local.to_array(), 75.0, 0.5)?;
        self.player_body_id = Some(id);
        Ok(id)
    }

    /// Step interactive fly or physics-driven walk movement on the ONE `ParryPhysicsWorld`.
    #[allow(clippy::too_many_arguments)]
    pub fn step_player(
        &mut self,
        dt: f32,
        move_fwd: f32,
        move_right: f32,
        move_up: f32,
        sprint: bool,
        jump: bool,
    ) -> Result<(), String> {
        self.sim_time_s += f64::from(dt);
        let fwd = self.forward_vec();
        let flat_fwd = DVec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let right = flat_fwd.cross(DVec3::Y).normalize_or_zero();

        if self.fly_mode {
            let speed = if sprint { 160.0 } else { 45.0 } * f64::from(dt);
            let delta = flat_fwd * (f64::from(move_fwd) * speed)
                + right * (f64::from(move_right) * speed)
                + DVec3::Y * (f64::from(move_up) * speed);
            self.player_pos = self.player_pos.offset(delta);
        } else {
            self.sync_physics_heightfields()?;
            let body_id = match self.player_body_id {
                Some(id) => id,
                None => self.place_walker_at(self.player_pos)?,
            };
            let walk_speed = if sprint { 12.0 } else { 6.0 };
            let vel_xz = flat_fwd * (f64::from(move_fwd) * walk_speed)
                + right * (f64::from(move_right) * walk_speed);
            // Fixed-step accumulator (60 Hz) so walking speed is frame-rate independent even below 30 fps.
            const FIXED_WALK_DT: f32 = 1.0 / 60.0;
            self.walk_accum_s = (self.walk_accum_s + dt.clamp(0.0, 0.25)).min(0.25);
            let mut want_jump = jump;
            while self.walk_accum_s >= FIXED_WALK_DT {
                if let Some(st) = self.physics.bodies_state().into_iter().find(|b| b.id == body_id) {
                    let vy = if want_jump && st.velocity[1].abs() < 0.25 {
                        want_jump = false;
                        6.5
                    } else {
                        st.velocity[1]
                    };
                    self.physics
                        .set_velocity(body_id, [vel_xz.x as f32, vy, vel_xz.z as f32]);
                }
                let _ = self.physics.step_n(FIXED_WALK_DT, 1)?;
                self.walk_accum_s -= FIXED_WALK_DT;
            }
            if let Some(st) = self.physics.bodies_state().into_iter().find(|b| b.id == body_id) {
                self.player_pos = WorldPos::new(
                    self.physics_origin.0[0] + f64::from(st.position[0]),
                    self.physics_origin.0[1] + f64::from(st.position[1]),
                    self.physics_origin.0[2] + f64::from(st.position[2]),
                );
            }
        }
        Ok(())
    }

    /// Cut the nearest intact tree to `player_pos` within `12 m` across the player's cell and
    /// its 8 neighboring loaded cells (in memory; no writes to `world_dir`).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn cut_nearest_tree_in_memory(&mut self) -> Option<aether_core::forest::TreeInstanceId> {
        let p = self.player_pos;
        let center = self.streamer.manifest.terrain_config.coord_for_world(p.0[0], p.0[2]);
        let max_d2 = 12.0 * 12.0;
        let mut best: Option<((i32, i32), usize, f64)> = None;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let coord = (center.0 + dx, center.1 + dz);
                if let Some(sec) = self.streamer.loaded.get(&coord) {
                    for (idx, t) in sec.trees.iter().enumerate() {
                        if t.stage != TreeStage::Intact {
                            continue;
                        }
                        let ddx = t.pos.0[0] - p.0[0];
                        let ddz = t.pos.0[2] - p.0[2];
                        let d2 = ddx * ddx + ddz * ddz;
                        if d2 <= max_d2 && best.is_none_or(|b| d2 < b.2) {
                            best = Some((coord, idx, d2));
                        }
                    }
                }
            }
        }
        let (coord, idx, _) = best?;
        let sec = self.streamer.loaded.get_mut(&coord)?;
        let t = &mut sec.trees[idx];
        let sp = self
            .streamer
            .manifest
            .forest_species
            .get(t.species_idx as usize)
            .cloned()
            .unwrap_or_else(TreeSpeciesDef::default_conifer);
        self.deltas.cut_tree(t.id, t.pos, &sp, self.sim_time_s);
        t.stage = TreeStage::Stump;
        t.growth_t = 0.0;
        Some(t.id)
    }
}

/// Entry point called from `aether-player/src/main.rs` when `--open-world <dir>` is passed.
/// - Without `--world-benchmark`: launches playable interactive Win32 fly & walk mode.
/// - With `--world-benchmark <out_dir>`: runs the automated 1080p Vulkan proof writing strictly to `<out_dir>`.
pub fn run_open_world(
    cfg: &CliConfig,
    world_dir: &Path,
    benchmark_dir: Option<&Path>,
    backends: wgpu::Backends,
) -> Result<(), String> {
    ensure_test_world_on_disk(world_dir)?;
    if let Some(ev_dir) = benchmark_dir {
        return run_open_world_benchmark(cfg, world_dir, ev_dir, backends);
    }
    run_interactive_open_world(cfg, world_dir, backends)
}

#[cfg(windows)]
fn run_interactive_open_world(
    cfg: &CliConfig,
    world_dir: &Path,
    backends: wgpu::Backends,
) -> Result<(), String> {
    use aether_render::SurfaceRenderer;
    use std::num::NonZeroIsize;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetForegroundWindow, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassW,
        ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, MSG,
        PM_REMOVE, SW_SHOW, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_QUIT, WNDCLASSW,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE | WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let hinstance = HINSTANCE(unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?.0);
    let class_name = w!("AetherOpenWorldWindow");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        hbrBackground: HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            PCWSTR(w!("Aether Open World (WASD/QE Fly, F Walk/Fly, Arrows Look, C Cut, Esc Quit)").as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            cfg.width.max(320) as i32,
            cfg.height.max(240) as i32,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }

    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rect);
    }
    let mut cur_w = (rect.right - rect.left).max(1) as u32;
    let mut cur_h = (rect.bottom - rect.top).max(1) as u32;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let create_win_surface = || -> Result<wgpu::Surface<'_>, String> {
        let raw_hwnd = NonZeroIsize::new(hwnd.0 as isize).ok_or("invalid HWND")?;
        let mut handle = Win32WindowHandle::new(raw_hwnd);
        handle.hinstance = NonZeroIsize::new(hinstance.0 as isize);
        unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: RawWindowHandle::Win32(handle),
                    raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                })
                .map_err(|e| format!("create_surface failed: {e}"))
        }
    };
    let surface = create_win_surface()?;
    let mut surface_renderer =
        pollster::block_on(SurfaceRenderer::open_pbr_taa(&instance, surface, cur_w, cur_h, false))
            .map_err(|e| format!("SurfaceRenderer init failed: {e}"))?;
    surface_renderer.renderer_mut().set_snapshot_default_ground(false);

    let start_pos = WorldPos::new(4_400.0, 140.0, 5_550.0);
    let mut rt = OpenWorldRuntime::open(world_dir, start_pos)?;
    for _ in 0..120 {
        let st = rt.streamer.update(&[rt.player_pos], Some(&rt.deltas), 0.0);
        if st.pending_requests == 0 && st.ready_queue_len == 0 && st.loaded_cells_count >= 9 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Some(h) = rt.loaded_height_at(start_pos.0[0], start_pos.0[2]) {
        rt.player_pos.0[1] = f64::from(h) + 28.0;
    }
    rt.active_render_origin = rt.player_pos;
    let mut aspect = cur_w as f32 / cur_h.max(1) as f32;
    let (init_frame, _) = build_frame_immediate(
        &rt.streamer,
        rt.active_render_origin,
        rt.forward_vec(),
        55.0,
        aspect,
        0.0,
        true,
        rt.render_cfg,
    );
    surface_renderer
        .renderer_mut()
        .set_open_world_frame(Some(&init_frame));

    let is_key = |vk: i32| unsafe { GetForegroundWindow() == hwnd && GetAsyncKeyState(vk) < 0 };
    let mut prev_f = false;
    let mut prev_c = false;
    let mut last_tick = Instant::now();
    let mut msg = MSG::default();

    'main_loop: loop {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if is_key(0x1B) {
            break;
        }

        // Handle WM_SIZE / client area resize cleanly by recreating the swapchain surface.
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let nw = (rect.right - rect.left).max(0) as u32;
        let nh = (rect.bottom - rect.top).max(0) as u32;
        if nw > 0 && nh > 0 && (nw != cur_w || nh != cur_h) {
            cur_w = nw;
            cur_h = nh;
            aspect = cur_w as f32 / cur_h.max(1) as f32;
            drop(surface_renderer);
            let next_surface = create_win_surface()?;
            surface_renderer = pollster::block_on(SurfaceRenderer::open_pbr_taa(
                &instance,
                next_surface,
                cur_w,
                cur_h,
                false,
            ))
            .map_err(|e| format!("SurfaceRenderer resize failed: {e}"))?;
            surface_renderer.renderer_mut().set_snapshot_default_ground(false);
            let (resized_frame, _) = build_frame_immediate(
                &rt.streamer,
                rt.active_render_origin,
                rt.forward_vec(),
                55.0,
                aspect,
                rt.sim_time_s as f32,
                true,
                rt.render_cfg,
            );
            surface_renderer
                .renderer_mut()
                .set_open_world_frame(Some(&resized_frame));
        }

        let now = Instant::now();
        let dt = (now - last_tick).as_secs_f32().clamp(1.0 / 240.0, 0.1);
        last_tick = now;

        let f_down = is_key(b'F' as i32);
        if f_down && !prev_f {
            rt.fly_mode = !rt.fly_mode;
            if !rt.fly_mode {
                let ground = rt
                    .loaded_height_at(rt.player_pos.0[0], rt.player_pos.0[2])
                    .unwrap_or(rt.player_pos.0[1] as f32);
                let walk_pos = WorldPos::new(
                    rt.player_pos.0[0],
                    f64::from(ground) + 1.5,
                    rt.player_pos.0[2],
                );
                let _ = rt.place_walker_at(walk_pos);
            }
        }
        prev_f = f_down;

        let c_down = is_key(b'C' as i32);
        if c_down && !prev_c && rt.cut_nearest_tree_in_memory().is_some() {
            rt.pending_build = Some(PendingFrameBuild::start(
                &rt.streamer,
                rt.player_pos,
                rt.forward_vec(),
                55.0,
                aspect,
                rt.render_cfg,
            ));
        }
        prev_c = c_down;

        let fwd = (if is_key(b'W' as i32) { 1.0 } else { 0.0 })
            - (if is_key(b'S' as i32) { 1.0 } else { 0.0 });
        let right = (if is_key(b'D' as i32) { 1.0 } else { 0.0 })
            - (if is_key(b'A' as i32) { 1.0 } else { 0.0 });
        let up = (if is_key(b'E' as i32) { 1.0 } else { 0.0 })
            - (if is_key(b'Q' as i32) { 1.0 } else { 0.0 });
        let sprint = is_key(0x10);
        let jump = is_key(0x20);
        if is_key(0x25) {
            rt.yaw -= 1.6 * dt;
        }
        if is_key(0x27) {
            rt.yaw += 1.6 * dt;
        }
        if is_key(0x26) {
            rt.pitch = (rt.pitch + 1.2 * dt).clamp(-1.35, 1.35);
        }
        if is_key(0x28) {
            rt.pitch = (rt.pitch - 1.2 * dt).clamp(-1.35, 1.35);
        }

        let _ = rt.step_player(dt, fwd, right, up, sprint, jump);
        let st = rt
            .streamer
            .update(&[rt.player_pos], Some(&rt.deltas), rt.sim_time_s);

        let eye_pos = if rt.fly_mode {
            rt.player_pos
        } else {
            WorldPos::new(
                rt.player_pos.0[0],
                rt.player_pos.0[1] + 1.2,
                rt.player_pos.0[2],
            )
        };
        let cam_off = (eye_pos.to_dvec3() - rt.active_render_origin.to_dvec3()).as_vec3();
        if rt.pending_build.is_none()
            && (cam_off.length() >= 40.0
                || !st.newly_integrated.is_empty()
                || !st.newly_unloaded.is_empty())
        {
            rt.pending_build = Some(PendingFrameBuild::start(
                &rt.streamer,
                eye_pos,
                rt.forward_vec(),
                55.0,
                aspect,
                rt.render_cfg,
            ));
        }
        if let Some(mut pb) = rt.pending_build.take() {
            if let Some(done_frame) = pb.step(&rt.streamer, rt.sim_time_s as f32, 1.5) {
                rt.active_render_origin = done_frame.camera_world;
                surface_renderer
                    .renderer_mut()
                    .set_open_world_frame(Some(&done_frame));
            } else {
                rt.pending_build = Some(pb);
            }
        }
        let final_off = (eye_pos.to_dvec3() - rt.active_render_origin.to_dvec3()).as_vec3();
        surface_renderer
            .renderer_mut()
            .update_open_world_camera_and_time(
                final_off,
                rt.forward_vec(),
                DVec3::Y,
                55.0,
                0.25,
                rt.render_cfg.zfar_m,
                rt.sim_time_s as f32,
            );
        if surface_renderer.present().is_err() {
            break;
        }
    }

    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

#[cfg(not(windows))]
fn run_interactive_open_world(
    _cfg: &CliConfig,
    _world_dir: &Path,
    _backends: wgpu::Backends,
) -> Result<(), String> {
    Err("interactive --open-world window requires Windows; pass --world-benchmark <out_dir> for headless offscreen runs on this platform".to_string())
}

fn run_open_world_benchmark(
    cfg: &CliConfig,
    world_dir: &Path,
    ev_dir: &Path,
    backends: wgpu::Backends,
) -> Result<(), String> {
    let (commit, git_dirty) = git_info();
    fs::create_dir_all(ev_dir).map_err(|e| format!("create evidence dir: {e}"))?;

    // Contention guard: sample GPU utilisation before this process touches the GPU.
    let contention = sample_gpu_contention();
    eprintln!("GPU contention guard: {}", contention.note);

    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("GPU adapter required for open-world benchmark (no silent skip): {e}"))?;
    let adapter_info = adapter.get_info();

    let mut renderer = pollster::block_on(Renderer::open_offscreen_on_adapter(
        cfg.width, cfg.height, &adapter, false,
    ))
    .map_err(|e| format!("open offscreen GPU renderer failed: {e}"))?;
    if renderer.backend() != RenderBackend::Wgpu {
        return Err("open-world proof requires active GPU backend (RenderBackend::Wgpu)".into());
    }
    renderer.set_snapshot_default_ground(false);

    let cam_7km = WorldPos::new(6_650.0, 260.0, 6_200.0);
    let mut rt = OpenWorldRuntime::open(world_dir, cam_7km)?;
    let render_cfg = rt.render_cfg;
    let aspect = cfg.width as f32 / cfg.height.max(1) as f32;
    let ev_rel = ev_dir.to_string_lossy().replace('\\', "/");

    // ------------------------------------------------------------------------
    // Proof A: 7 km Off-Centre Survey Pylon Visibility + Projected AABB Check (1920x1080)
    // ------------------------------------------------------------------------
    for _ in 0..80 {
        let st = rt.streamer.update(&[cam_7km], Some(&rt.deltas), 0.0);
        if st.pending_requests == 0 && st.ready_queue_len == 0 && st.loaded_cells_count >= 6 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    let pylon_lm = rt
        .streamer
        .visible_landmarks(cam_7km)
        .into_iter()
        .find(|l| l.id == "west_survey_pylon")
        .ok_or_else(|| "west_survey_pylon not visible in HLOD table at 7 km".to_string())?
        .clone();
    let pylon_dist_m = cam_7km.horizontal_distance_m(pylon_lm.base_pos);
    let pylon_mid = WorldPos::new(
        pylon_lm.base_pos.0[0],
        pylon_lm.base_pos.0[1] + f64::from(pylon_lm.height_m) * 0.55,
        pylon_lm.base_pos.0[2],
    );
    let fwd_7km = (pylon_mid.to_dvec3() - cam_7km.to_dvec3()).normalize();

    let pylon_box = project_world_aabb(
        WorldPos::new(
            pylon_lm.base_pos.0[0] - f64::from(pylon_lm.radius_m) * 1.1,
            pylon_lm.base_pos.0[1],
            pylon_lm.base_pos.0[2] - f64::from(pylon_lm.radius_m) * 0.5,
        ),
        WorldPos::new(
            pylon_lm.base_pos.0[0] + f64::from(pylon_lm.radius_m) * 1.1,
            pylon_lm.base_pos.0[1] + f64::from(pylon_lm.height_m) * 1.05,
            pylon_lm.base_pos.0[2] + f64::from(pylon_lm.radius_m) * 0.5,
        ),
        cam_7km,
        fwd_7km,
        45.0,
        aspect,
        cfg.width,
        cfg.height,
    )
    .ok_or_else(|| "west_survey_pylon projected outside viewport at 7 km".to_string())?;
    let pylon_box_w = pylon_box[2] - pylon_box[0];
    let pylon_box_h = pylon_box[3] - pylon_box[1];

    let (frame_pylon_on, _) = build_frame_immediate(
        &rt.streamer,
        cam_7km,
        fwd_7km,
        45.0,
        aspect,
        1.0,
        true,
        render_cfg,
    );
    renderer.set_open_world_frame(Some(&frame_pylon_on));
    renderer.frame();
    let rgba_pylon_on = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;
    write_rgba_png(&ev_dir.join("landmark_from_7km.png"), &rgba_pylon_on, cfg.width, cfg.height)?;

    let (frame_pylon_off, _) = build_frame_immediate(
        &rt.streamer,
        cam_7km,
        fwd_7km,
        45.0,
        aspect,
        1.0,
        false,
        render_cfg,
    );
    renderer.set_open_world_frame(Some(&frame_pylon_off));
    renderer.frame();
    let rgba_pylon_off = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;

    // Verify changed pixels strictly INSIDE the projected screen-space AABB of the landmark.
    let mut pylon_in_box_diff_px = 0usize;
    let w_usize = cfg.width as usize;
    for y in pylon_box[1]..pylon_box[3] {
        for x in pylon_box[0]..pylon_box[2] {
            let i = (y as usize * w_usize + x as usize) * 4;
            let dr = rgba_pylon_on[i].abs_diff(rgba_pylon_off[i]);
            let dg = rgba_pylon_on[i + 1].abs_diff(rgba_pylon_off[i + 1]);
            let db = rgba_pylon_on[i + 2].abs_diff(rgba_pylon_off[i + 2]);
            if dr.max(dg).max(db) > 10 {
                pylon_in_box_diff_px += 1;
            }
        }
    }
    if pylon_box_w < 6 || pylon_box_h < 18 || pylon_in_box_diff_px < 120 {
        return Err(format!(
            "{:.0} m survey pylon at {pylon_dist_m:.0} m failed projected-AABB visibility (box={}x{}, in_box_diff_px={pylon_in_box_diff_px})",
            pylon_lm.height_m, pylon_box_w, pylon_box_h
        ));
    }

    // ------------------------------------------------------------------------
    // Proof B: Whole-Frame Timed Cell-Crossing 1080p Forest Flyover (< 100 m/s, p95 >= 60 FPS)
    // ------------------------------------------------------------------------
    let fly_start_probe = WorldPos::new(3_940.0, 140.0, 5_060.0);
    for _ in 0..160 {
        let st = rt.streamer.update(&[fly_start_probe], Some(&rt.deltas), 0.0);
        if st.pending_requests == 0 && st.ready_queue_len == 0 && st.loaded_cells_count >= 9 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // Verify dense forest sector (4,5) has >= 100,000 trees.
    let center_sector_trees = rt.streamer.loaded.get(&(4, 5)).map_or(0, |s| s.trees.len());
    if center_sector_trees < 100_000 {
        return Err(format!(
            "forest sector (4,5) has {center_sector_trees} trees (expected >= 100,000)"
        ));
    }

    let start_ground = rt
        .loaded_height_at(fly_start_probe.0[0], fly_start_probe.0[2])
        .unwrap_or(95.0);
    let fly_start = WorldPos::new(
        fly_start_probe.0[0],
        f64::from(start_ground) + 28.0,
        fly_start_probe.0[2],
    );
    let fwd_forest = DVec3::new(0.70, -0.15, -0.70).normalize();

    let (init_forest_frame, total_resident_trees) = build_frame_immediate(
        &rt.streamer,
        fly_start,
        fwd_forest,
        55.0,
        aspect,
        0.0,
        true,
        render_cfg,
    );
    let forest_lod0_count = init_forest_frame.forest_lod0.len();
    let forest_lod1_count = init_forest_frame.forest_lod1.len();
    let forest_impostor_count = init_forest_frame.forest_impostors.len();
    if forest_lod0_count == 0 || forest_lod1_count == 0 || forest_impostor_count == 0 {
        return Err(format!(
            "expected all 3 forest LOD tiers active during 1080p flyover (lod0={forest_lod0_count}, lod1={forest_lod1_count}, impostors={forest_impostor_count})"
        ));
    }

    renderer.set_open_world_frame(Some(&init_forest_frame));
    for i in 0..20 {
        renderer.update_open_world_camera_and_time(
            Vec3::ZERO,
            fwd_forest,
            DVec3::Y,
            55.0,
            0.25,
            render_cfg.zfar_m,
            i as f32 / 60.0,
        );
        renderer.frame();
        renderer.wait_gpu();
    }
    let rgba_forest = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;
    write_rgba_png(
        &ev_dir.join("forest_1080p_flyover.png"),
        &rgba_forest,
        cfg.width,
        cfg.height,
    )?;

    // Fixed-path traversal: the camera ping-pongs along one diagonal segment through the dense
    // forest (about 1.4 km per leg, 90 m/s), so every run visits the same cells in the same
    // order. `WARMUP_FRAMES` run first at the path start and are not recorded; the next
    // `FLY_FRAMES` (>= 3,600) are timed. Every timed frame measures the ENTIRE frame:
    // streamer.update + incremental rebuild slice + GPU buffer/uniform update + renderer.frame()
    // + renderer.wait_gpu().
    const WARMUP_FRAMES: u32 = 180;
    const FLY_FRAMES: u32 = 3_600;
    const LEG_FRAMES: u32 = 900;
    const STEP_DX: f64 = 1.06;
    const STEP_DZ: f64 = -1.06;
    const CAMERA_HEIGHT_ABOVE_GROUND_M: f64 = 28.0;
    let mut frame_times_ms = Vec::with_capacity(FLY_FRAMES as usize);
    let mut max_stream_integrate_ms = 0.0f64;
    let mut active_origin = fly_start;
    let mut pending_build: Option<PendingFrameBuild> = None;
    let mut pending_started_frame: Option<u32> = None;
    let mut max_rebuild_latency_frames = 0u32;
    let mut incremental_swaps = 0u32;
    let mut cells_streamed_in = 0usize;
    let mut cells_unloaded = 0usize;
    let mut cam_y = fly_start.0[1];
    let mut prev_cam = fly_start;
    let mut path_length_m = 0.0f64;

    for step in 0..(WARMUP_FRAMES + FLY_FRAMES) {
        let t0 = Instant::now();
        let path_i = step.saturating_sub(WARMUP_FRAMES);
        let leg_pos = path_i % (2 * LEG_FRAMES);
        let u = f64::from(if leg_pos <= LEG_FRAMES {
            leg_pos
        } else {
            2 * LEG_FRAMES - leg_pos
        });
        let cam_x = fly_start.0[0] + u * STEP_DX;
        let cam_z = fly_start.0[2] + u * STEP_DZ;
        // Follow the terrain at a fixed height (at most 1 m of vertical change per frame).
        let target_y = rt
            .loaded_height_at(cam_x, cam_z)
            .map_or(cam_y, |g| f64::from(g) + CAMERA_HEIGHT_ABOVE_GROUND_M);
        cam_y += (target_y - cam_y).clamp(-1.0, 1.0);
        let cam_fly = WorldPos::new(cam_x, cam_y, cam_z);
        let i = step;
        let st = rt
            .streamer
            .update(&[cam_fly], Some(&rt.deltas), f64::from(i) / 60.0);
        max_stream_integrate_ms = max_stream_integrate_ms.max(st.integrate_ms);
        cells_streamed_in += st.newly_integrated.len();
        cells_unloaded += st.newly_unloaded.len();

        let time_s = (20 + i) as f32 / 60.0;
        let cam_offset = (cam_fly.to_dvec3() - active_origin.to_dvec3()).as_vec3();

        if pending_build.is_none()
            && (cam_offset.length() >= 48.0
                || !st.newly_integrated.is_empty()
                || !st.newly_unloaded.is_empty())
        {
            pending_build = Some(PendingFrameBuild::start(
                &rt.streamer,
                cam_fly,
                fwd_forest,
                55.0,
                aspect,
                render_cfg,
            ));
            pending_started_frame = Some(i);
        }

        if let Some(mut pb) = pending_build.take() {
            if let Some(done_frame) = pb.step(&rt.streamer, time_s, 2.5) {
                active_origin = done_frame.camera_world;
                renderer.set_open_world_frame(Some(&done_frame));
                incremental_swaps += 1;
                if let Some(start_f) = pending_started_frame.take() {
                    max_rebuild_latency_frames = max_rebuild_latency_frames.max(i - start_f + 1);
                }
            } else {
                pending_build = Some(pb);
            }
        }

        let final_offset = (cam_fly.to_dvec3() - active_origin.to_dvec3()).as_vec3();
        renderer.update_open_world_camera_and_time(
            final_offset,
            fwd_forest,
            DVec3::Y,
            55.0,
            0.25,
            render_cfg.zfar_m,
            time_s,
        );
        renderer.frame();
        renderer.wait_gpu();
        if step >= WARMUP_FRAMES {
            frame_times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            path_length_m += prev_cam.horizontal_distance_m(cam_fly);
        }
        prev_cam = cam_fly;
    }

    let flight_distance_m = path_length_m;
    let flight_speed_mps = (STEP_DX * STEP_DX + STEP_DZ * STEP_DZ).sqrt() * 60.0;
    let flight_speed_ok = flight_speed_mps < 100.0;
    let stats = FrameStats::from_ms(&frame_times_ms)
        .ok_or_else(|| "no timed frames recorded".to_string())?;
    let (mean_ms, p50_ms, p95_ms, p99_ms, max_ms) = (
        stats.mean_ms,
        stats.p50_ms,
        stats.p95_ms,
        stats.p99_ms,
        stats.max_ms,
    );
    let fps_from_mean = 1000.0 / mean_ms.max(1e-4);
    let fps_from_p95 = 1000.0 / p95_ms.max(1e-4);
    let meets_60fps_p95 = p95_ms <= 16.667;
    let streaming_ok = cells_streamed_in >= 2;
    let rebuild_latency_ok = max_rebuild_latency_frames <= 30;

    // ------------------------------------------------------------------------
    // Proof B2: Unobstructed River + Road Spline Capture & Projected Corridor Check
    // ------------------------------------------------------------------------
    let _ = rt.streamer.force_load_cell((4, 5), Some(&rt.deltas), 0.0)?;
    let spl_ground = rt
        .loaded_height_at(SPLINE_CLEARING_X, SPLINE_CLEARING_Z)
        .unwrap_or(85.0);
    let spline_cam = WorldPos::new(
        SPLINE_CLEARING_X - 42.0,
        f64::from(spl_ground) + 36.0,
        SPLINE_CLEARING_Z + 46.0,
    );
    let spline_target = WorldPos::new(
        SPLINE_CLEARING_X + 12.0,
        f64::from(spl_ground) - 2.0,
        SPLINE_CLEARING_Z - 14.0,
    );
    let spline_fwd = (spline_target.to_dvec3() - spline_cam.to_dvec3()).normalize();
    let (spline_frame, _) = build_frame_immediate(
        &rt.streamer,
        spline_cam,
        spline_fwd,
        55.0,
        aspect,
        2.0,
        true,
        render_cfg,
    );
    renderer.set_open_world_frame(Some(&spline_frame));
    renderer.frame();
    let rgba_spline = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;
    write_rgba_png(
        &ev_dir.join("river_and_road_splines.png"),
        &rgba_spline,
        cfg.width,
        cfg.height,
    )?;

    // Verify blue river pixels along projected valley_river centerline AND grey road pixels along projected highland_road.
    let mut river_visible_samples = 0usize;
    let mut road_visible_samples = 0usize;
    for step in -4i32..=4 {
        let rx = SPLINE_CLEARING_X + f64::from(step) * 8.0;
        let rz = 5_405.0 + f64::from(step) * 1.3;
        if let Some(ry) = rt.loaded_height_at(rx, rz) {
            if let Some((sx, sy)) = project_world_point(
                WorldPos::new(rx, f64::from(ry), rz),
                spline_cam,
                spline_fwd,
                55.0,
                aspect,
                cfg.width,
                cfg.height,
            ) {
                if sx >= 0 && sx < cfg.width as i32 && sy >= 0 && sy < cfg.height as i32 {
                    let i = (sy as usize * w_usize + sx as usize) * 4;
                    if rgba_spline[i + 2] > rgba_spline[i].saturating_add(12) {
                        river_visible_samples += 1;
                    }
                }
            }
        }
        let rdx = SPLINE_CLEARING_X + f64::from(step) * 8.0;
        let rdz = 5_475.0 + f64::from(step) * 1.4;
        if let Some(rdy) = rt.loaded_height_at(rdx, rdz) {
            if let Some((sx, sy)) = project_world_point(
                WorldPos::new(rdx, f64::from(rdy), rdz),
                spline_cam,
                spline_fwd,
                55.0,
                aspect,
                cfg.width,
                cfg.height,
            ) {
                if sx >= 0 && sx < cfg.width as i32 && sy >= 0 && sy < cfg.height as i32 {
                    let i = (sy as usize * w_usize + sx as usize) * 4;
                    // Road asphalt is neutral dark/mid grey (R, G, B close together, not green grass).
                    let r = rgba_spline[i];
                    let g = rgba_spline[i + 1];
                    let b = rgba_spline[i + 2];
                    if g.abs_diff(r) <= 18 && b.abs_diff(r) <= 18 {
                        road_visible_samples += 1;
                    }
                }
            }
        }
    }
    if river_visible_samples < 3 || road_visible_samples < 3 {
        return Err(format!(
            "river_and_road_splines.png visibility check failed (river_samples={river_visible_samples}, road_samples={road_visible_samples})"
        ));
    }

    // ------------------------------------------------------------------------
    // Proof C: Multi-Group Async Streaming Across 4 Separated Corners
    // ------------------------------------------------------------------------
    let four_groups = [
        WorldPos::new(500.0, 120.0, 500.0),
        WorldPos::new(7_500.0, 120.0, 500.0),
        WorldPos::new(500.0, 120.0, 7_500.0),
        WorldPos::new(7_500.0, 120.0, 7_500.0),
    ];
    let mut multi_stats = rt.streamer.update(&four_groups, Some(&rt.deltas), 10.0);
    for _ in 0..160 {
        multi_stats = rt.streamer.update(&four_groups, Some(&rt.deltas), 10.0);
        max_stream_integrate_ms = max_stream_integrate_ms.max(multi_stats.integrate_ms);
        if multi_stats.pending_requests == 0
            && multi_stats.ready_queue_len == 0
            && multi_stats.loaded_cells_count >= 16
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if multi_stats.loaded_cells_count < 16 {
        return Err(format!(
            "4 separated corner groups expected >= 16 loaded cells, got {}",
            multi_stats.loaded_cells_count
        ));
    }

    // ------------------------------------------------------------------------
    // Proof D: Walk on the ONE Runtime `ParryPhysicsWorld` + Cave Hole Drop-Through
    // ------------------------------------------------------------------------
    let _ = rt.streamer.force_load_cell((4, 5), Some(&rt.deltas), 10.0)?;
    rt.fly_mode = false;
    let solid_h1 = rt
        .loaded_height_at(4_200.0, 5_200.0)
        .ok_or("sector (4,5) height missing")?;
    let _ = rt.place_walker_at(WorldPos::new(4_200.0, f64::from(solid_h1) + 2.0, 5_200.0))?;
    for _ in 0..120 {
        rt.step_player(1.0 / 60.0, 0.0, 0.0, 0.0, false, false)?;
    }
    let walk_y1 = rt.player_pos.0[1] as f32;

    // Walk forward across the slope on the SAME runtime physics world.
    for _ in 0..60 {
        rt.step_player(1.0 / 60.0, 1.0, 0.0, 0.0, false, false)?;
    }
    let walk_x2 = rt.player_pos.0[0];
    let walk_z2 = rt.player_pos.0[2];
    let solid_h2 = rt
        .loaded_height_at(walk_x2, walk_z2)
        .ok_or("sector (4,5) walked height missing")?;
    let walk_y2 = rt.player_pos.0[1] as f32;
    let walk_err_m = (walk_y1 - (solid_h1 + 0.5))
        .abs()
        .max((walk_y2 - (solid_h2 + 0.5)).abs());
    if walk_err_m > 0.45 {
        return Err(format!(
            "runtime heightfield walk collision mismatch: err={walk_err_m:.3} m (p1={walk_y1} vs {}, p2={walk_y2} vs {})",
            solid_h1 + 0.5,
            solid_h2 + 0.5
        ));
    }

    let hole_h = rt
        .loaded_height_at(4_600.0, 5_650.0)
        .ok_or("cave hole height missing")?;
    let _ = rt.place_walker_at(WorldPos::new(4_600.0, f64::from(hole_h) + 1.5, 5_650.0))?;
    for _ in 0..120 {
        rt.step_player(1.0 / 60.0, 0.0, 0.0, 0.0, false, false)?;
    }
    let hole_y = rt.player_pos.0[1] as f32;
    if hole_y >= hole_h - 10.0 {
        return Err(format!(
            "player over cave hole did not fall through (y={hole_y}, surface={hole_h})"
        ));
    }

    // ------------------------------------------------------------------------
    // Proof E: Eye-Level Unobstructed Cut Stump -> Save -> Reload -> Blocker -> Regrow
    // ------------------------------------------------------------------------
    // Pick the tree closest to the edge of the empty 18 m meadow clearing so standing inside
    // the clearing gives a 100% unobstructed eye-level view of the stump and regrown conifer.
    let clearing_center = WorldPos::new(SHOWCASE_CLEARING_X, 0.0, SHOWCASE_CLEARING_Z);
    let cut_target = {
        let sec45 = rt.streamer.loaded.get(&(4, 5)).ok_or("sector (4,5) not loaded")?;
        sec45
            .trees
            .iter()
            .min_by(|a, b| {
                a.pos
                    .horizontal_distance_m(clearing_center)
                    .total_cmp(&b.pos.horizontal_distance_m(clearing_center))
            })
            .map(|t| t.pos)
            .ok_or_else(|| "no trees in sector (4,5)".to_string())?
    };

    let cut_id = {
        let species = rt.streamer.manifest.forest_species.clone();
        let sec45 = rt.streamer.loaded.get_mut(&(4, 5)).unwrap();
        rt.deltas
            .cut_nearest_tree(&mut sec45.trees, &species, cut_target, 2.0, 100.0)
            .ok_or_else(|| "failed to cut clearing-edge showcase tree".to_string())?
    };
    // Write benchmark delta file strictly inside `ev_dir` (NEVER inside `world_dir`), then remove temp file.
    let delta_path = ev_dir.join("_benchmark_forest_deltas.json");
    let delta_bytes = rt.deltas.save_json(&delta_path)?;
    let mut reloaded_deltas = ForestDeltaStore::load_json(&delta_path)?;
    let _ = fs::remove_file(&delta_path);

    if reloaded_deltas.evaluate_stage(cut_id, 200.0).0 != TreeStage::Stump {
        return Err("cut tree did not stay Stump after save & reload".into());
    }

    // Position eye-level camera inside the empty clearing 9 m from `cut_target`, looking straight at it.
    let to_clearing = (clearing_center.to_dvec3() - cut_target.to_dvec3())
        .with_y(0.0)
        .normalize();
    let stump_cam = WorldPos::new(
        cut_target.0[0] + to_clearing.x * 10.5,
        cut_target.0[1] + 2.6,
        cut_target.0[2] + to_clearing.z * 10.5,
    );
    let stump_fwd = (WorldPos::new(cut_target.0[0], cut_target.0[1] + 2.4, cut_target.0[2]).to_dvec3()
        - stump_cam.to_dvec3())
    .normalize();

    let stump_box = project_world_aabb(
        WorldPos::new(cut_target.0[0] - 0.7, cut_target.0[1], cut_target.0[2] - 0.7),
        WorldPos::new(cut_target.0[0] + 0.7, cut_target.0[1] + 1.1, cut_target.0[2] + 0.7),
        stump_cam,
        stump_fwd,
        55.0,
        aspect,
        cfg.width,
        cfg.height,
    )
    .ok_or("stump projected outside viewport")?;
    let canopy_box = project_world_aabb(
        WorldPos::new(cut_target.0[0] - 2.6, cut_target.0[1] + 2.2, cut_target.0[2] - 2.6),
        WorldPos::new(cut_target.0[0] + 2.6, cut_target.0[1] + 12.0, cut_target.0[2] + 2.6),
        stump_cam,
        stump_fwd,
        55.0,
        aspect,
        cfg.width,
        cfg.height,
    )
    .ok_or("canopy projected outside viewport")?;

    if let Some(sec45) = rt.streamer.loaded.get_mut(&(4, 5)) {
        reloaded_deltas.apply_to_cell_instances((4, 5), &mut sec45.trees, Some(&sec45.subcell_offsets), 200.0);
    }
    let (stump_frame, _) = build_frame_immediate(
        &rt.streamer,
        stump_cam,
        stump_fwd,
        55.0,
        aspect,
        3.0,
        true,
        render_cfg,
    );
    renderer.set_open_world_frame(Some(&stump_frame));
    renderer.frame();
    let rgba_stump = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;
    write_rgba_png(&ev_dir.join("tree_cut_stump.png"), &rgba_stump, cfg.width, cfg.height)?;

    // Render stump-off reference from the exact same camera so we verify stump visibility
    // by on-vs-off pixel diff strictly inside `stump_box` (not by a loose colour heuristic).
    let mut stump_off_frame = stump_frame.clone();
    stump_off_frame.forest_stumps.clear();
    renderer.set_open_world_frame(Some(&stump_off_frame));
    renderer.frame();
    let rgba_stump_off = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;

    // Place building blocker -> advance past regrow_duration_s -> stays BlockedStump.
    let regrow_s = rt.streamer.manifest.forest_species[0].regrow_duration_s;
    reloaded_deltas.add_building_blocker("test_foundation", cut_target, 4.0)?;
    let past_regrow = 100.0 + regrow_s + 60.0;
    if reloaded_deltas.evaluate_stage(cut_id, past_regrow).0 != TreeStage::BlockedStump {
        return Err("building blocker failed to prevent tree regrowth".into());
    }
    reloaded_deltas.remove_building_blocker("test_foundation");
    let regrown_n = reloaded_deltas.tick_regrowth(past_regrow);
    if regrown_n != 1 || reloaded_deltas.delta_count() != 0 {
        return Err(format!(
            "tree failed to regrow cleanly (regrown={regrown_n}, remaining_deltas={})",
            reloaded_deltas.delta_count()
        ));
    }
    if let Some(sec45) = rt.streamer.loaded.get_mut(&(4, 5)) {
        reloaded_deltas.apply_to_instances(&mut sec45.trees, past_regrow);
    }
    let (regrown_frame, _) = build_frame_immediate(
        &rt.streamer,
        stump_cam,
        stump_fwd,
        55.0,
        aspect,
        4.0,
        true,
        render_cfg,
    );
    renderer.set_open_world_frame(Some(&regrown_frame));
    renderer.frame();
    let rgba_regrown = pollster::block_on(renderer.capture_rgba()).map_err(|e| e.to_string())?;
    write_rgba_png(&ev_dir.join("tree_regrown.png"), &rgba_regrown, cfg.width, cfg.height)?;

    // Subject visibility checks strictly inside projected stump_box (stump on vs off) and canopy_box.
    let mut stump_on_vs_off_diff_px = 0usize;
    for y in stump_box[1]..stump_box[3] {
        for x in stump_box[0]..stump_box[2] {
            let i = (y as usize * w_usize + x as usize) * 4;
            let dr = rgba_stump[i].abs_diff(rgba_stump_off[i]);
            let dg = rgba_stump[i + 1].abs_diff(rgba_stump_off[i + 1]);
            let db = rgba_stump[i + 2].abs_diff(rgba_stump_off[i + 2]);
            if dr.max(dg).max(db) > 10 {
                stump_on_vs_off_diff_px += 1;
            }
        }
    }
    let mut canopy_diff_in_box_px = 0usize;
    for y in canopy_box[1]..canopy_box[3] {
        for x in canopy_box[0]..canopy_box[2] {
            let i = (y as usize * w_usize + x as usize) * 4;
            let dr = rgba_stump[i].abs_diff(rgba_regrown[i]);
            let dg = rgba_stump[i + 1].abs_diff(rgba_regrown[i + 1]);
            let db = rgba_stump[i + 2].abs_diff(rgba_regrown[i + 2]);
            if dr.max(dg).max(db) > 10 {
                canopy_diff_in_box_px += 1;
            }
        }
    }
    if stump_on_vs_off_diff_px < 120 || canopy_diff_in_box_px < 1_000 {
        return Err(format!(
            "tree stump/regrow projected-AABB check failed (stump_on_vs_off_diff_px={stump_on_vs_off_diff_px}, canopy_diff_in_box_px={canopy_diff_in_box_px})"
        ));
    }

    let mut failures: Vec<String> = Vec::new();
    if !flight_speed_ok {
        failures.push(format!("flight speed {flight_speed_mps:.1} m/s must stay below 100 m/s"));
    }
    if !streaming_ok {
        failures.push(format!(
            "expected >= 2 newly streamed sectors during timed frames, got {cells_streamed_in}"
        ));
    }
    if !rebuild_latency_ok {
        failures.push(format!(
            "incremental frame rebuild latency {max_rebuild_latency_frames} frames exceeded the 30-frame bound"
        ));
    }
    if !meets_60fps_p95 {
        failures.push(format!(
            "p95 {p95_ms:.2} ms ({fps_from_p95:.1} fps) is slower than 60 fps"
        ));
    }
    if let Some(limit) = cfg.assert_p99_ms {
        if p99_ms > limit {
            failures.push(format!("p99 {p99_ms:.3} ms exceeds --assert-p99-ms {limit}"));
        }
    }
    if let Some(limit) = cfg.assert_hitches {
        if stats.hitch_count > limit as usize {
            failures.push(format!(
                "{} hitch frames exceed --assert-hitches {limit}",
                stats.hitch_count
            ));
        }
    }
    if contention.contended {
        failures.push(format!("contended run: {}", contention.note));
    }
    let run_pass = failures.is_empty() && contention.may_record_as_passing();

    let hlod_max_dist_m = rt.streamer.manifest.streaming_config.hlod_max_distance_m;
    let real_args: Vec<String> = std::env::args().map(|a| sanitize_cli_arg(&a)).collect();
    let result = json!({
        "date": utc_date_iso(),
        "commit": commit,
        "git_dirty": git_dirty,
        "command": real_args.join(" "),
        "pass": run_pass,
        "failures": failures,
        "contention": contention.to_json(),
        "contended": contention.contended,
        "asserted": {
            "assert_p99_ms": cfg.assert_p99_ms,
            "assert_hitches": cfg.assert_hitches,
        },
        "world_source": "generated deterministically by ensure_test_world_on_disk (seed 2026_1204), not an authored world",
        "gpu": {
            "active": true,
            "adapter": adapter_info.name,
            "backend": format!("{:?}", adapter_info.backend),
            "device_type": format!("{:?}", adapter_info.device_type),
            "resolution": [cfg.width, cfg.height],
        },
        "world": {
            "size_m": [8000, 8000],
            "sectors_total": 64,
            "sector_size_m": 1000,
            "height_range_m": [0.0, 1500.0],
            "far_terrain_hlod_mesh_distance_m": hlod_max_dist_m,
            "far_terrain_hlod_grid": "9x9_with_18m_skirts_and_canopy",
        },
        "landmark_7km_visibility": {
            "id": pylon_lm.id,
            "distance_m": (pylon_dist_m * 100.0).round() / 100.0,
            "height_m": pylon_lm.height_m,
            "projected_aabb_px": pylon_box,
            "projected_size_px": [pylon_box_w, pylon_box_h],
            "in_box_diff_pixels": pylon_in_box_diff_px,
            "capture": format!("{ev_rel}/landmark_from_7km.png"),
        },
        "forest_1080p_flyover": {
            "center_sector_trees": center_sector_trees,
            "resident_trees_in_3x3_window": total_resident_trees,
            "rendered_lod0": forest_lod0_count,
            "rendered_lod1": forest_lod1_count,
            "rendered_impostors": forest_impostor_count,
            "frames_measured": stats.frames,
            "warmup_frames": WARMUP_FRAMES,
            "path": "fixed ping-pong diagonal, 900 frames per leg, terrain-following at 28 m",
            "gpu_synced_per_frame": true,
            "whole_frame_timed": true,
            "flight_distance_m": (flight_distance_m * 100.0).round() / 100.0,
            "flight_speed_mps": (flight_speed_mps * 100.0).round() / 100.0,
            "cells_streamed_in_during_flight": cells_streamed_in,
            "cells_unloaded_during_flight": cells_unloaded,
            "incremental_gpu_swaps": incremental_swaps,
            "max_rebuild_latency_frames": max_rebuild_latency_frames,
            "frame_time_stats": stats.to_json(),
            "mean_frame_ms": (mean_ms * 1000.0).round() / 1000.0,
            "p50_frame_ms": (p50_ms * 1000.0).round() / 1000.0,
            "p95_frame_ms": (p95_ms * 1000.0).round() / 1000.0,
            "p99_frame_ms": (p99_ms * 1000.0).round() / 1000.0,
            "p99_9_frame_ms": (stats.p999_ms * 1000.0).round() / 1000.0,
            "max_frame_ms": (max_ms * 1000.0).round() / 1000.0,
            "hitch_count": stats.hitch_count,
            "fps_from_mean": (fps_from_mean * 100.0).round() / 100.0,
            "fps_from_p95": (fps_from_p95 * 100.0).round() / 100.0,
            "meets_60fps_p95": meets_60fps_p95,
            "capture": format!("{ev_rel}/forest_1080p_flyover.png"),
            "splines_capture": format!("{ev_rel}/river_and_road_splines.png"),
            "river_corridor_visible_samples": river_visible_samples,
            "road_corridor_visible_samples": road_visible_samples,
        },
        "streaming": {
            "four_separated_groups_loaded_cells": multi_stats.loaded_cells_count,
            "avg_cell_disk_load_ms": (multi_stats.avg_cell_disk_load_ms * 1000.0).round() / 1000.0,
            "max_stream_integrate_ms": (max_stream_integrate_ms * 1000.0).round() / 1000.0,
            "stream_integrate_under_2ms": max_stream_integrate_ms <= 2.0,
            "max_cell_memory_bytes": multi_stats.max_cell_memory_bytes,
            "memory_budget_bytes_per_cell": rt.streamer.manifest.streaming_config.memory_budget_bytes_per_cell,
            "budget_exceeded_cells": multi_stats.budget_exceeded_cells,
        },
        "physics_heightfield_walk": {
            "uses_single_runtime_physics_world": true,
            "solid_terrain_height_m": (solid_h1 * 1000.0).round() / 1000.0,
            "walker_rest_y_m": (walk_y1 * 1000.0).round() / 1000.0,
            "walked_terrain_height_2_m": (solid_h2 * 1000.0).round() / 1000.0,
            "walker_2_rest_y_m": (walk_y2 * 1000.0).round() / 1000.0,
            "height_error_m": (walk_err_m * 1000.0).round() / 1000.0,
            "cave_hole_surface_y_m": (hole_h * 1000.0).round() / 1000.0,
            "cave_hole_drop_y_m": (hole_y * 1000.0).round() / 1000.0,
        },
        "tree_lifecycle_sparse_deltas": {
            "cut_tree_id": [cut_id.cell_x, cut_id.cell_z, cut_id.local_idx],
            "regrow_duration_s_default": regrow_s,
            "saved_delta_bytes_for_1_cut_tree": delta_bytes,
            "persisted_as_stump_after_reload": true,
            "blocked_by_building_past_regrow_time": true,
            "regrown_after_blocker_removed": true,
            "remaining_deltas_after_regrow": reloaded_deltas.delta_count(),
            "projected_stump_aabb_px": stump_box,
            "stump_on_vs_off_diff_pixels": stump_on_vs_off_diff_px,
            "projected_canopy_aabb_px": canopy_box,
            "canopy_regrow_diff_pixels_in_box": canopy_diff_in_box_px,
            "stump_capture": format!("{ev_rel}/tree_cut_stump.png"),
            "regrown_capture": format!("{ev_rel}/tree_regrown.png"),
        }
    });

    // A contended run is never recorded under the normal evidence name.
    let result_name = if contention.contended {
        "result.contended.json"
    } else {
        "result.json"
    };
    fs::write(
        ev_dir.join(result_name),
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write result.json: {e}"))?;

    println!(
        "aether-player open-world benchmark: frames={} p50={:.2} ms p99.9={:.2} ms hitches={} contended={} | mean={:.2} ms ({:.1} fps), p95={:.2} ms ({:.1} fps), p99={:.2} ms, max={:.2} ms, speed={:.1} m/s, streamed_in={}, rebuild_lat={}f, pylon_7km_in_box_px={}, stump_diff_px={}, canopy_diff_px={}",
        stats.frames, p50_ms, stats.p999_ms, stats.hitch_count, contention.contended, mean_ms, fps_from_mean, p95_ms, fps_from_p95, p99_ms, max_ms, flight_speed_mps, cells_streamed_in, max_rebuild_latency_frames, pylon_in_box_diff_px, stump_on_vs_off_diff_px, canopy_diff_in_box_px
    );

    if !run_pass {
        return Err(format!(
            "open-world benchmark failed: {}",
            failures.join("; ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::open_terrain::{OpenTerrain, TerrainConfig};
    use aether_core::world_stream::{StreamingConfig, WorldDiskStore};

    #[test]
    fn fixed_step_walking_matches_across_30hz_and_120hz() {
        let dir = std::env::temp_dir().join(format!(
            "aether_player_walk_fixed_step_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            min_height_m: 0.0,
            max_height_m: 200.0,
            ..TerrainConfig::default()
        };
        let terrain = OpenTerrain::new_flat(cfg, 10.0).unwrap();
        let store = WorldDiskStore::new(&dir);
        store
            .export_world(
                "walk_test",
                1234,
                &terrain,
                StreamingConfig::default(),
                vec![TreeSpeciesDef::default_conifer()],
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
            .unwrap();

        let start = WorldPos::new(500.0, 10.6, 500.0);

        // Run 2.0 s at 30 Hz (60 frames of 1/30 s)
        let mut rt_30 = OpenWorldRuntime::open(&dir, start).unwrap();
        let _ = rt_30.streamer.force_load_cell((0, 0), None, 0.0).unwrap();
        rt_30.fly_mode = false;
        rt_30.yaw = 0.0;
        rt_30.pitch = 0.0;
        rt_30.place_walker_at(start).unwrap();
        for _ in 0..60 {
            rt_30
                .step_player(1.0 / 30.0, 1.0, 0.0, 0.0, false, false)
                .unwrap();
        }
        let dist_30 = start.horizontal_distance_m(rt_30.player_pos);

        // Run 2.0 s at 120 Hz (240 frames of 1/120 s)
        let mut rt_120 = OpenWorldRuntime::open(&dir, start).unwrap();
        let _ = rt_120.streamer.force_load_cell((0, 0), None, 0.0).unwrap();
        rt_120.fly_mode = false;
        rt_120.yaw = 0.0;
        rt_120.pitch = 0.0;
        rt_120.place_walker_at(start).unwrap();
        for _ in 0..240 {
            rt_120
                .step_player(1.0 / 120.0, 1.0, 0.0, 0.0, false, false)
                .unwrap();
        }
        let dist_120 = start.horizontal_distance_m(rt_120.player_pos);

        let _ = fs::remove_dir_all(&dir);
        assert!(
            dist_30 > 8.0,
            "expected walker at 30 Hz to move > 8 m, got {dist_30:.3} m"
        );
        assert!(
            (dist_30 - dist_120).abs() < 0.15,
            "30 Hz ({dist_30:.4} m) and 120 Hz ({dist_120:.4} m) walking distances must match"
        );
    }
}
