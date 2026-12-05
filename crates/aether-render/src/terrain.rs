//! Terrain Clipmap + Interactive Brush Sculpting + GPU-Instanced Wind Foliage.
//!
//! Provides a procedural mountain/valley heightfield with raise/flatten/smooth brushes,
//! 4-layer slope+altitude auto-splat PBR shading, and a single-draw GPU-instanced
//! wind-swaying foliage field supporting 65,536+ grass/shrub/tree instances.
//! Zero GPU cost when terrain & foliage are inactive.

use crate::temporal::{HDR_FORMAT, MOTION_FORMAT};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::Mat4;
use wgpu::util::DeviceExt;

const TERRAIN_WGSL: &str = include_str!("terrain.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct TerrainVertexGpu {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    splat_weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TerrainUniformsGpu {
    view_proj: [[f32; 4]; 4],
    camera_pos_time: [f32; 4],
    light_dir_intensity: [f32; 4],
    light_color_height: [f32; 4],
    wind_params: [f32; 4],
}

/// CPU heightfield terrain with procedural mountain-valley generation and interactive sculpting brushes.
#[derive(Clone, Debug)]
pub struct TerrainSystem {
    pub width: u32,
    pub depth: u32,
    pub world_size: f32,
    pub height_scale: f32,
    pub heights: Vec<f32>,
    pub splat_weights: Option<Vec<[f32; 4]>>,
}

fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((x >> ((x >> 28).wrapping_add(4))) ^ x).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

fn value_noise_2d(x: f32, z: f32, seed: u32) -> f32 {
    let xi = x.floor() as i32;
    let zi = z.floor() as i32;
    let fx = x - xi as f32;
    let fz = z - zi as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uz = fz * fz * (3.0 - 2.0 * fz);

    let sample = |ix: i32, iz: i32| -> f32 {
        let h = hash_u32(
            (ix as u32)
                .wrapping_mul(374_761_393)
                .wrapping_add((iz as u32).wrapping_mul(668_265_263))
                ^ seed,
        );
        (h as f32) * (1.0 / 4_294_967_295.0)
    };
    let a = sample(xi, zi);
    let b = sample(xi + 1, zi);
    let c = sample(xi, zi + 1);
    let d = sample(xi + 1, zi + 1);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uz
}

fn fbm_2d(mut x: f32, mut z: f32, seed: u32, octaves: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    for oct in 0..octaves {
        sum += value_noise_2d(x, z, seed.wrapping_add(oct * 1013)) * amp;
        norm += amp;
        x *= 2.03;
        z *= 2.03;
        amp *= 0.5;
    }
    if norm > 0.0 {
        sum / norm
    } else {
        0.0
    }
}

impl TerrainSystem {
    /// Generate a procedural mountain-valley heightfield (`w x d` samples).
    pub fn generate_mountain_valley(w: u32, d: u32, seed: u32) -> Self {
        let width = w.max(2);
        let depth = d.max(2);
        let world_size = 128.0f32;
        let height_scale = 24.0f32;
        let mut heights = vec![0.0f32; (width as usize) * (depth as usize)];

        for iz in 0..depth {
            let vz = iz as f32 / (depth - 1) as f32;
            let wz = (vz - 0.5) * 2.0;
            for ix in 0..width {
                let vx = ix as f32 / (width - 1) as f32;
                let wx = (vx - 0.5) * 2.0;

                // Winding central valley carved between surrounding alpine ridges
                let valley_center = (wz * 2.2).sin() * 0.25;
                let valley_dist = ((wx - valley_center).abs() * 1.45).clamp(0.0, 1.5);
                let valley_mask = (valley_dist * valley_dist).min(1.0);

                let base = fbm_2d(vx * 5.0, vz * 5.0, seed, 5);
                let ridge_raw = 1.0 - (fbm_2d(vx * 9.0 + 13.7, vz * 9.0 - 7.3, seed ^ 0x5A5A, 4) * 2.0 - 1.0).abs();
                let ridge = ridge_raw * ridge_raw;

                let h_norm = (base * 0.45 + ridge * 0.55) * (0.12 + 0.88 * valley_mask);
                heights[(iz * width + ix) as usize] = h_norm * height_scale;
            }
        }

        Self {
            width,
            depth,
            world_size,
            height_scale,
            heights,
            splat_weights: None,
        }
    }

    /// Construct a terrain system from an externally decoded heightfield and optional 4-channel splatmap weights.
    ///
    /// # Coordinate and Row-Order Convention
    ///
    /// - The terrain covers an origin-centered square spanning `[-world_size / 2, +world_size / 2]`
    ///   along both `X` (west to east) and `Z` (north `-Z` to south `+Z`).
    /// - `heights` is row-major with index `iz * width + ix`, where:
    ///   - columns `ix = 0..width` run west to east (`-X` to `+X`), and
    ///   - rows `iz = 0..depth` run north to south (`-Z` to `+Z`).
    ///
    ///   Callers importing south-to-north row-major heightfields must reverse the row order before passing `heights`.
    /// - Each grid cell `(ix, iz)` emits two triangles `[i00, i01, i10]` and `[i10, i01, i11]`
    ///   (sharing the south-west `(ix, iz + 1)` to north-east `(ix + 1, iz)` diagonal).
    /// - [`Self::height_at`] evaluates bilinear interpolation over the grid samples.
    pub fn from_heightfield(
        width: u32,
        depth: u32,
        world_size: f32,
        height_scale: f32,
        heights: Vec<f32>,
        splat_weights: Option<Vec<[f32; 4]>>,
    ) -> Result<Self, String> {
        if width < 2 || depth < 2 {
            return Err(format!(
                "terrain heightfield dimensions must be >= 2x2 (got {width}x{depth})"
            ));
        }
        if !world_size.is_finite() || world_size <= 0.0 {
            return Err(format!("terrain world_size must be finite and > 0 (got {world_size})"));
        }
        if !height_scale.is_finite() || height_scale <= 0.0 {
            return Err(format!(
                "terrain height_scale must be finite and > 0 (got {height_scale})"
            ));
        }
        let expected_len = (width as usize)
            .checked_mul(depth as usize)
            .ok_or_else(|| "terrain heightfield dimensions overflow usize".to_string())?;
        if heights.len() != expected_len {
            return Err(format!(
                "terrain heights length {} does not match {width}x{depth} ({expected_len})",
                heights.len()
            ));
        }
        if let Some((idx, val)) = heights.iter().enumerate().find(|(_, h)| !h.is_finite()) {
            return Err(format!(
                "terrain heightfield contains non-finite height {val} at sample {idx}"
            ));
        }
        if let Some(ref weights) = splat_weights {
            if weights.len() != expected_len {
                return Err(format!(
                    "terrain splat_weights length {} does not match {width}x{depth} ({expected_len})",
                    weights.len()
                ));
            }
            for (idx, w) in weights.iter().enumerate() {
                if !w.iter().all(|c| c.is_finite()) {
                    return Err(format!(
                        "terrain splat_weights contains non-finite value at sample {idx}"
                    ));
                }
            }
        }
        Ok(Self {
            width,
            depth,
            world_size,
            height_scale,
            heights,
            splat_weights,
        })
    }

    fn world_to_grid(&self, x: f32, z: f32) -> (f32, f32) {
        let half = self.world_size * 0.5;
        let u = ((x + half) / self.world_size).clamp(0.0, 1.0);
        let v = ((z + half) / self.world_size).clamp(0.0, 1.0);
        (u * (self.width - 1) as f32, v * (self.depth - 1) as f32)
    }

    fn grid_to_world(&self, ix: u32, iz: u32) -> (f32, f32) {
        let half = self.world_size * 0.5;
        let u = ix as f32 / (self.width - 1) as f32;
        let v = iz as f32 / (self.depth - 1) as f32;
        (u * self.world_size - half, v * self.world_size - half)
    }

    /// Bilinearly interpolated world-space terrain height at `(x, z)`.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let (gx, gz) = self.world_to_grid(x, z);
        let x0 = (gx.floor() as u32).min(self.width - 1);
        let z0 = (gz.floor() as u32).min(self.depth - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let z1 = (z0 + 1).min(self.depth - 1);
        let tx = gx - x0 as f32;
        let tz = gz - z0 as f32;

        let h00 = self.heights[(z0 * self.width + x0) as usize];
        let h10 = self.heights[(z0 * self.width + x1) as usize];
        let h01 = self.heights[(z1 * self.width + x0) as usize];
        let h11 = self.heights[(z1 * self.width + x1) as usize];
        let hx0 = h00 + (h10 - h00) * tx;
        let hx1 = h01 + (h11 - h01) * tx;
        hx0 + (hx1 - hx0) * tz
    }

    /// Analytic central-difference surface normal at `(x, z)`.
    pub fn normal_at(&self, x: f32, z: f32) -> [f32; 3] {
        let step = self.world_size / (self.width.max(self.depth) - 1) as f32;
        let hl = self.height_at(x - step, z);
        let hr = self.height_at(x + step, z);
        let hd = self.height_at(x, z - step);
        let hu = self.height_at(x, z + step);
        let nx = hl - hr;
        let ny = 2.0 * step;
        let nz = hd - hu;
        let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
        [nx / len, ny / len, nz / len]
    }

    /// Raise (or lower if `strength < 0`) terrain heights within `radius` around `(x, z)` with smoothstep falloff.
    pub fn sculpt_raise(&mut self, x: f32, z: f32, radius: f32, strength: f32) {
        let _ = self.try_sculpt_raise(x, z, radius, strength);
    }

    /// Validated version of [`Self::sculpt_raise`] rejecting non-finite parameters, negative radius, or height overflow.
    pub fn try_sculpt_raise(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        strength: f32,
    ) -> Result<(), String> {
        if !x.is_finite() || !z.is_finite() || !radius.is_finite() || !strength.is_finite() {
            return Err("terrain sculpt_raise requires finite parameters".to_string());
        }
        if radius < 0.0 {
            return Err(format!("terrain sculpt_raise radius ({radius}) must be >= 0.0"));
        }
        let r = radius.max(0.01);
        let r2 = r * r;
        if !r2.is_finite() {
            return Err(format!("terrain sculpt_raise radius ({radius}) overflows"));
        }
        let mut next = self.heights.clone();
        for iz in 0..self.depth {
            for ix in 0..self.width {
                let (wx, wz) = self.grid_to_world(ix, iz);
                let dx = wx - x;
                let dz = wz - z;
                let d2 = dx * dx + dz * dz;
                if d2 < r2 {
                    let t = 1.0 - (d2.sqrt() / r);
                    let falloff = t * t * (3.0 - 2.0 * t);
                    let idx = (iz * self.width + ix) as usize;
                    let updated = next[idx] + strength * falloff;
                    if !updated.is_finite() {
                        return Err("terrain sculpt_raise produced non-finite height".to_string());
                    }
                    next[idx] = updated;
                }
            }
        }
        self.heights = next;
        Ok(())
    }

    /// Flatten terrain heights toward `target_h` within `radius` around `(x, z)`.
    pub fn sculpt_flatten(&mut self, x: f32, z: f32, radius: f32, target_h: f32, strength: f32) {
        let _ = self.try_sculpt_flatten(x, z, radius, target_h, strength);
    }

    /// Validated version of [`Self::sculpt_flatten`] rejecting non-finite parameters, negative radius, or height overflow.
    pub fn try_sculpt_flatten(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        target_h: f32,
        strength: f32,
    ) -> Result<(), String> {
        if !x.is_finite()
            || !z.is_finite()
            || !radius.is_finite()
            || !target_h.is_finite()
            || !strength.is_finite()
        {
            return Err("terrain sculpt_flatten requires finite parameters".to_string());
        }
        if radius < 0.0 {
            return Err(format!("terrain sculpt_flatten radius ({radius}) must be >= 0.0"));
        }
        let r = radius.max(0.01);
        let r2 = r * r;
        if !r2.is_finite() {
            return Err(format!("terrain sculpt_flatten radius ({radius}) overflows"));
        }
        let s = strength.clamp(0.0, 1.0);
        let mut next = self.heights.clone();
        for iz in 0..self.depth {
            for ix in 0..self.width {
                let (wx, wz) = self.grid_to_world(ix, iz);
                let dx = wx - x;
                let dz = wz - z;
                let d2 = dx * dx + dz * dz;
                if d2 < r2 {
                    let t = 1.0 - (d2.sqrt() / r);
                    let falloff = t * t * (3.0 - 2.0 * t) * s;
                    let idx = (iz * self.width + ix) as usize;
                    let updated = next[idx] + (target_h - next[idx]) * falloff;
                    if !updated.is_finite() {
                        return Err("terrain sculpt_flatten produced non-finite height".to_string());
                    }
                    next[idx] = updated;
                }
            }
        }
        self.heights = next;
        Ok(())
    }

    /// Smooth terrain heights within `radius` around `(x, z)` using a 3x3 box filter.
    pub fn sculpt_smooth(&mut self, x: f32, z: f32, radius: f32, strength: f32) {
        let _ = self.try_sculpt_smooth(x, z, radius, strength);
    }

    /// Validated version of [`Self::sculpt_smooth`] rejecting non-finite parameters, negative radius, or height overflow.
    pub fn try_sculpt_smooth(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        strength: f32,
    ) -> Result<(), String> {
        if !x.is_finite() || !z.is_finite() || !radius.is_finite() || !strength.is_finite() {
            return Err("terrain sculpt_smooth requires finite parameters".to_string());
        }
        if radius < 0.0 {
            return Err(format!("terrain sculpt_smooth radius ({radius}) must be >= 0.0"));
        }
        let r = radius.max(0.01);
        let r2 = r * r;
        if !r2.is_finite() {
            return Err(format!("terrain sculpt_smooth radius ({radius}) overflows"));
        }
        let s = strength.clamp(0.0, 1.0);
        let orig = self.heights.clone();
        let mut next = orig.clone();
        for iz in 0..self.depth {
            for ix in 0..self.width {
                let (wx, wz) = self.grid_to_world(ix, iz);
                let dx = wx - x;
                let dz = wz - z;
                let d2 = dx * dx + dz * dz;
                if d2 < r2 {
                    let mut sum = 0.0f32;
                    let mut cnt = 0.0f32;
                    for oz in -1i32..=1 {
                        let nz = (iz as i32 + oz).clamp(0, self.depth as i32 - 1) as u32;
                        for ox in -1i32..=1 {
                            let nx = (ix as i32 + ox).clamp(0, self.width as i32 - 1) as u32;
                            sum += orig[(nz * self.width + nx) as usize];
                            cnt += 1.0;
                        }
                    }
                    let avg = sum / cnt;
                    let t = 1.0 - (d2.sqrt() / r);
                    let falloff = t * t * (3.0 - 2.0 * t) * s;
                    let idx = (iz * self.width + ix) as usize;
                    let updated = orig[idx] + (avg - orig[idx]) * falloff;
                    if !updated.is_finite() {
                        return Err("terrain sculpt_smooth produced non-finite height".to_string());
                    }
                    next[idx] = updated;
                }
            }
        }
        self.heights = next;
        Ok(())
    }

    fn build_mesh(&self) -> (Vec<TerrainVertexGpu>, Vec<u32>) {
        let w = self.width;
        let d = self.depth;
        let mut verts = Vec::with_capacity((w * d) as usize);
        let step_x = self.world_size / (w - 1) as f32;
        let step_z = self.world_size / (d - 1) as f32;

        for iz in 0..d {
            let v = iz as f32 / (d - 1) as f32;
            let z = (v - 0.5) * self.world_size;
            for ix in 0..w {
                let u = ix as f32 / (w - 1) as f32;
                let x = (u - 0.5) * self.world_size;
                let h = self.heights[(iz * w + ix) as usize];

                let x_l = ix.saturating_sub(1);
                let x_r = (ix + 1).min(w - 1);
                let z_d = iz.saturating_sub(1);
                let z_u = (iz + 1).min(d - 1);
                let hl = self.heights[(iz * w + x_l) as usize];
                let hr = self.heights[(iz * w + x_r) as usize];
                let hd = self.heights[(z_d * w + ix) as usize];
                let hu = self.heights[(z_u * w + ix) as usize];
                let dx_span = ((x_r - x_l).max(1) as f32) * step_x;
                let dz_span = ((z_u - z_d).max(1) as f32) * step_z;
                let nx = (hl - hr) / dx_span;
                let nz = (hd - hu) / dz_span;
                let len = (nx * nx + 1.0 + nz * nz).sqrt();

                let idx = (iz * w + ix) as usize;
                let splat = self
                    .splat_weights
                    .as_ref()
                    .and_then(|sw| sw.get(idx).copied())
                    .unwrap_or([0.0; 4]);
                verts.push(TerrainVertexGpu {
                    position: [x, h, z],
                    normal: [nx / len, 1.0 / len, nz / len],
                    uv: [u, v],
                    splat_weights: splat,
                });
            }
        }

        let mut indices = Vec::with_capacity(((w - 1) * (d - 1) * 6) as usize);
        for iz in 0..(d - 1) {
            for ix in 0..(w - 1) {
                let i00 = iz * w + ix;
                let i10 = i00 + 1;
                let i01 = i00 + w;
                let i11 = i01 + 1;
                indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
            }
        }
        (verts, indices)
    }
}

/// A single GPU-instanced wind-swaying foliage instance (grass, shrub, or tree).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FoliageInstance {
    pub pos: [f32; 3],
    pub scale: f32,
    pub yaw: f32,
    /// `0` = grass blade cluster, `1` = shrub, `2` = pine/alpine tree.
    pub kind: u32,
    pub wind_phase: f32,
    pub _pad: f32,
}

/// Procedural foliage scattering helper.
pub struct FoliageField;

impl FoliageField {
    /// Scatter up to `count` foliage instances across grass/valley regions of `terrain`,
    /// automatically avoiding steep cliffs and high snow peaks.
    pub fn scatter_on_terrain(terrain: &TerrainSystem, count: usize, seed: u32) -> Vec<FoliageInstance> {
        let mut out = Vec::with_capacity(count);
        let half = terrain.world_size * 0.48;
        let mut state = seed ^ 0x9E37_79B9;
        let mut next_f32 = || -> f32 {
            state = hash_u32(state.wrapping_add(1));
            (state as f32) * (1.0 / 4_294_967_295.0)
        };

        let max_attempts = count.saturating_mul(4).max(count);
        for _ in 0..max_attempts {
            if out.len() >= count {
                break;
            }
            let x = (next_f32() * 2.0 - 1.0) * half;
            let z = (next_f32() * 2.0 - 1.0) * half;
            let y = terrain.height_at(x, z);
            let n = terrain.normal_at(x, z);
            let norm_h = y / terrain.height_scale.max(1.0);
            let slope = 1.0 - n[1];
            // Skip steep rock cliffs and high snow peaks
            if slope > 0.36 || norm_h > 0.78 {
                continue;
            }
            let r_kind = next_f32();
            let (kind, scale) = if r_kind > 0.94 {
                (2u32, 0.8 + next_f32() * 0.9)
            } else if r_kind > 0.80 {
                (1u32, 0.6 + next_f32() * 0.7)
            } else {
                (0u32, 0.55 + next_f32() * 0.85)
            };
            out.push(FoliageInstance {
                pos: [x, y, z],
                scale,
                yaw: next_f32() * std::f32::consts::TAU,
                kind,
                wind_phase: next_f32() * std::f32::consts::TAU,
                _pad: 0.0,
            });
        }
        out
    }
}

/// GPU renderer for `TerrainSystem` heightfield meshes.
pub struct TerrainGpu {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
    height_scale: f32,
}

impl TerrainGpu {
    pub fn new(device: &wgpu::Device, terrain: &TerrainSystem, temporal: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-terrain-wgsl"),
            source: wgpu::ShaderSource::Wgsl(TERRAIN_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-terrain-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-terrain-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-terrain-u"),
            size: std::mem::size_of::<TerrainUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-terrain-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32x4,
            },
        ];
        let mut targets = vec![
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        if temporal {
            targets.push(Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
            targets.push(Some(wgpu::ColorTargetState {
                format: MOTION_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
        }

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-terrain-pipe"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_terrain"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TerrainVertexGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal {
                    "fs_terrain_temporal"
                } else {
                    "fs_terrain"
                }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let (verts, indices) = terrain.build_mesh();
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-terrain-vb"),
            contents: cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-terrain-ib"),
            contents: cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            pipeline,
            uniform_buf,
            bind_group,
            vb,
            ib,
            index_count: indices.len() as u32,
            height_scale: terrain.height_scale,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw<'a>(
        &'a self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'a>,
        view_proj: Mat4,
        camera_pos: [f32; 3],
        time_s: f32,
        light_dir: [f32; 3],
        light_color: [f32; 3],
        light_intensity: f32,
    ) {
        let u = TerrainUniformsGpu {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos_time: [camera_pos[0], camera_pos[1], camera_pos[2], time_s],
            light_dir_intensity: [light_dir[0], light_dir[1], light_dir[2], light_intensity],
            light_color_height: [
                light_color[0],
                light_color[1],
                light_color[2],
                self.height_scale,
            ],
            wind_params: [0.8, 0.6, 1.0, 120.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vb.slice(..));
        pass.set_index_buffer(self.ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

/// GPU-instanced wind-swaying foliage renderer (single draw call for 65,536+ instances).
pub struct FoliageGpu {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    instance_count: u32,
}

impl FoliageGpu {
    pub fn new(device: &wgpu::Device, instances: &[FoliageInstance], temporal: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-foliage-wgsl"),
            source: wgpu::ShaderSource::Wgsl(TERRAIN_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-foliage-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-foliage-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-foliage-u"),
            size: std::mem::size_of::<TerrainUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-foliage-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32,
            },
            wgpu::VertexAttribute {
                offset: 20,
                shader_location: 3,
                format: wgpu::VertexFormat::Uint32,
            },
            wgpu::VertexAttribute {
                offset: 24,
                shader_location: 4,
                format: wgpu::VertexFormat::Float32,
            },
        ];
        let mut targets = vec![
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        if temporal {
            targets.push(Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
            targets.push(Some(wgpu::ColorTargetState {
                format: MOTION_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
        }

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-foliage-pipe"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_foliage"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FoliageInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal {
                    "fs_foliage_temporal"
                } else {
                    "fs_foliage"
                }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let dummy = [FoliageInstance {
            pos: [0.0; 3],
            scale: 0.0,
            yaw: 0.0,
            kind: 0,
            wind_phase: 0.0,
            _pad: 0.0,
        }];
        let contents = if instances.is_empty() {
            cast_slice(&dummy)
        } else {
            cast_slice(instances)
        };
        let instance_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-foliage-inst-vb"),
            contents,
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            pipeline,
            uniform_buf,
            bind_group,
            instance_buf,
            instance_count: instances.len() as u32,
        }
    }

    pub fn instance_count(&self) -> u32 {
        self.instance_count
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw<'a>(
        &'a self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'a>,
        view_proj: Mat4,
        camera_pos: [f32; 3],
        time_s: f32,
        light_dir: [f32; 3],
        light_color: [f32; 3],
        light_intensity: f32,
    ) {
        if self.instance_count == 0 {
            return;
        }
        let u = TerrainUniformsGpu {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos_time: [camera_pos[0], camera_pos[1], camera_pos[2], time_s],
            light_dir_intensity: [light_dir[0], light_dir[1], light_dir[2], light_intensity],
            light_color_height: [light_color[0], light_color[1], light_color[2], 24.0],
            wind_params: [0.85, 0.52, 1.0, 140.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instance_buf.slice(..));
        // 12 vertices = 2 crossed quads per instance
        pass.draw(0..12, 0..self.instance_count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_heightfield_validates_dimensions_finiteness_and_splat_weights() {
        assert!(TerrainSystem::from_heightfield(1, 4, 64.0, 10.0, vec![0.0; 4], None).is_err());
        assert!(TerrainSystem::from_heightfield(4, 4, 64.0, 10.0, vec![0.0; 15], None).is_err());
        assert!(TerrainSystem::from_heightfield(2, 2, 64.0, 10.0, vec![0.0, f32::NAN, 0.0, 0.0], None).is_err());
        assert!(TerrainSystem::from_heightfield(
            2,
            2,
            64.0,
            10.0,
            vec![0.0; 4],
            Some(vec![[1.0, 0.0, 0.0, 0.0]; 3]),
        )
        .is_err());

        let heights = vec![0.0, 4.0, 4.0, 8.0];
        let splats = vec![
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let terrain = TerrainSystem::from_heightfield(2, 2, 32.0, 10.0, heights, Some(splats))
            .expect("valid heightfield + splat_weights");
        assert!((terrain.height_at(0.0, 0.0) - 4.0).abs() < 1e-4);
        let (verts, indices) = terrain.build_mesh();
        assert_eq!(verts.len(), 4);
        assert_eq!(indices.len(), 6);
        assert_eq!(verts[2].splat_weights, [0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn terrain_wgsl_parses_with_naga() {
        let module = naga::front::wgsl::parse_str(TERRAIN_WGSL).expect("terrain.wgsl must parse");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator.validate(&module).expect("terrain.wgsl must validate");
    }

    #[test]
    fn try_sculpt_rejects_non_finite_and_preserves_heights_t5() {
        let mut terrain = TerrainSystem::generate_mountain_valley(9, 9, 42);
        let baseline = terrain.heights.clone();

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(terrain.try_sculpt_raise(0.0, 0.0, 6.0, bad).is_err());
            assert!(terrain.try_sculpt_raise(bad, 0.0, 6.0, 1.0).is_err());
            assert!(terrain.try_sculpt_flatten(0.0, 0.0, 6.0, bad, 0.5).is_err());
            assert!(terrain.try_sculpt_smooth(0.0, 0.0, bad, 0.5).is_err());
        }
        assert!(terrain.try_sculpt_raise(0.0, 0.0, -1.0, 1.0).is_err());
        assert_eq!(terrain.heights, baseline);
        assert!(terrain.heights.iter().all(|h| h.is_finite()));
    }

    #[test]
    fn from_heightfield_row_order_is_north_to_south_with_sw_ne_diagonal() {
        // 2x2 grid covering [-10, +10] on X and Z:
        //   row iz=0 (north, z=-10): NW(x=-10)=1.0, NE(x=+10)=2.0
        //   row iz=1 (south, z=+10): SW(x=-10)=3.0, SE(x=+10)=4.0
        let terrain = TerrainSystem::from_heightfield(
            2,
            2,
            20.0,
            10.0,
            vec![1.0, 2.0, 3.0, 4.0],
            None,
        )
        .expect("valid 2x2 heightfield");

        assert!((terrain.height_at(-10.0, -10.0) - 1.0).abs() < 1e-5, "NW (-X,-Z)");
        assert!((terrain.height_at(10.0, -10.0) - 2.0).abs() < 1e-5, "NE (+X,-Z)");
        assert!((terrain.height_at(-10.0, 10.0) - 3.0).abs() < 1e-5, "SW (-X,+Z)");
        assert!((terrain.height_at(10.0, 10.0) - 4.0).abs() < 1e-5, "SE (+X,+Z)");

        let (verts, indices) = terrain.build_mesh();
        assert_eq!(verts.len(), 4);
        assert_eq!(verts[0].position, [-10.0, 1.0, -10.0]); // i00: NW
        assert_eq!(verts[1].position, [10.0, 2.0, -10.0]);  // i10: NE
        assert_eq!(verts[2].position, [-10.0, 3.0, 10.0]);  // i01: SW
        assert_eq!(verts[3].position, [10.0, 4.0, 10.0]);   // i11: SE
        // Both triangles share the SW (2) -> NE (1) diagonal.
        assert_eq!(indices, vec![0, 2, 1, 1, 2, 3]);
    }
}
