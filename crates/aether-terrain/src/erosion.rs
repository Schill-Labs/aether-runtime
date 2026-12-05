//! Deterministic hydraulic (Hans Beyer 2015) and thermal (Musgrave 1989) terrain erosion.
//!
//! Both passes operate on a contiguous floating-point elevation grid spanning all loaded tiles
//! so channels, alluvial fans, and talus scree cross tile boundaries seamlessly before quantizing
//! back into 16-bit tile storage.

use crate::heightmap::TiledHeightmap;
use crate::noise::Rng64;
use serde::{Deserialize, Serialize};
use std::f32::consts::SQRT_2;

/// Parameters for particle-based hydraulic erosion (Hans Beyer 2015 Lagrangian droplet model).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HydraulicErosionConfig {
    /// Fixed PRNG seed for reproducible droplet trajectories.
    pub seed: u64,
    /// Number of water droplets simulated across the heightfield.
    pub droplet_count: u32,
    /// Maximum integration steps per droplet.
    pub max_lifetime: u32,
    /// Directional inertia in `[0.0, 1.0)` (`0.0` follows steepest gradient immediately).
    pub inertia: f32,
    /// Multiplier for sediment carrying capacity.
    pub sediment_capacity_factor: f32,
    /// Minimum slope floor used in capacity calculation (`>= 0.0`).
    pub min_sediment_capacity: f32,
    /// Fraction of deficit capacity eroded per step (`0.0..=1.0`).
    pub erode_speed: f32,
    /// Fraction of excess sediment deposited per step (`0.0..=1.0`).
    pub deposit_speed: f32,
    /// Fraction of water volume evaporated per step (`0.0..=1.0`).
    pub evaporate_speed: f32,
    /// Gravity acceleration scaling droplet speed gain downhill.
    pub gravity: f32,
    /// Radius of the circular erosion brush in grid cells (`1..=8`).
    pub erosion_radius: u32,
    /// Initial water volume per droplet.
    pub initial_water: f32,
    /// Initial droplet speed.
    pub initial_speed: f32,
}

impl Default for HydraulicErosionConfig {
    fn default() -> Self {
        Self {
            seed: 9001,
            droplet_count: 15_000,
            max_lifetime: 48,
            inertia: 0.08,
            sediment_capacity_factor: 4.0,
            min_sediment_capacity: 0.01,
            erode_speed: 0.30,
            deposit_speed: 0.30,
            evaporate_speed: 0.02,
            gravity: 4.0,
            erosion_radius: 3,
            initial_water: 1.0,
            initial_speed: 1.0,
        }
    }
}

/// Parameters for thermal weathering / talus-angle slope relaxation (Musgrave 1989).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThermalErosionConfig {
    /// Number of Jacobi relaxation sweeps.
    pub iterations: u32,
    /// Angle of repose in degrees (`1.0..=89.0`); slopes steeper than this shed material downhill.
    pub talus_angle_deg: f32,
    /// Material transfer rate per sweep (`0.0..=0.5`, clamped at `0.5` for unconditional stability).
    pub rate: f32,
    /// Use 8-neighbor Moore stencil (true) or 4-neighbor von Neumann stencil (false).
    pub use_8_neighbors: bool,
}

impl Default for ThermalErosionConfig {
    fn default() -> Self {
        Self {
            iterations: 32,
            talus_angle_deg: 38.0,
            rate: 0.35,
            use_8_neighbors: true,
        }
    }
}

/// Diagnostic summary returned by an erosion pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ErosionStats {
    /// Total elevation removed from grid cells (sum in meters).
    pub total_eroded_m: f64,
    /// Total elevation deposited onto grid cells (sum in meters).
    pub total_deposited_m: f64,
    /// Sum of all cell heights before erosion (meters).
    pub mass_before_m: f64,
    /// Sum of all cell heights after erosion (meters).
    pub mass_after_m: f64,
    /// Peak adjacent-cell slope angle in degrees before erosion.
    pub max_slope_before_deg: f32,
    /// Peak adjacent-cell slope angle in degrees after erosion.
    pub max_slope_after_deg: f32,
    /// Number of droplets or relaxation iterations executed.
    pub steps_executed: u64,
}

struct ErosionBrush {
    offsets: Vec<(i32, i32, f32)>,
}

impl ErosionBrush {
    fn new(radius: u32) -> Self {
        let r = radius.clamp(1, 8) as i32;
        let rf = r as f32;
        let mut offsets = Vec::new();
        let mut weight_sum = 0.0f32;
        for dz in -r..=r {
            for dx in -r..=r {
                let dist = ((dx * dx + dz * dz) as f32).sqrt();
                if dist < rf {
                    let w = 1.0 - dist / rf;
                    weight_sum += w;
                    offsets.push((dx, dz, w));
                }
            }
        }
        if weight_sum > 0.0 {
            for (_, _, w) in &mut offsets {
                *w /= weight_sum;
            }
        } else {
            offsets.push((0, 0, 1.0));
        }
        Self { offsets }
    }
}

/// Apply deterministic particle-based hydraulic erosion to `heightmap` in place.
pub fn erode_hydraulic(
    heightmap: &mut TiledHeightmap,
    cfg: &HydraulicErosionConfig,
) -> ErosionStats {
    let Some((mut grid, width, height, min_c)) = heightmap.extract_contiguous_f32() else {
        return ErosionStats::default();
    };
    if width < 3 || height < 3 || cfg.droplet_count == 0 {
        return ErosionStats::default();
    }

    let cell_size = heightmap.spec.cell_size_m();
    let min_h = heightmap.spec.min_height_m;
    let max_h = heightmap.spec.max_height_m;
    let mass_before: f64 = grid.iter().map(|&h| f64::from(h)).sum();
    let max_slope_before = max_grid_slope_deg(&grid, width, height, cell_size);

    let brush = ErosionBrush::new(cfg.erosion_radius);
    let inertia = cfg.inertia.clamp(0.0, 0.99);
    let erode_speed = cfg.erode_speed.clamp(0.0, 1.0);
    let deposit_speed = cfg.deposit_speed.clamp(0.0, 1.0);
    let evaporate_speed = cfg.evaporate_speed.clamp(0.0, 0.99);
    let min_cap = cfg.min_sediment_capacity.max(0.0);
    let cap_factor = cfg.sediment_capacity_factor.max(0.0);
    let gravity = cfg.gravity.max(0.0);

    let mut rng = Rng64::new(cfg.seed);
    let mut total_eroded = 0.0f64;
    let mut total_deposited = 0.0f64;

    for _ in 0..cfg.droplet_count {
        let mut pos_x = rng.range_f32(1.0, (width - 2) as f32);
        let mut pos_z = rng.range_f32(1.0, (height - 2) as f32);
        let mut dir_x = 0.0f32;
        let mut dir_z = 0.0f32;
        let mut speed = cfg.initial_speed.max(0.01);
        let mut water = cfg.initial_water.max(0.01);
        let mut sediment = 0.0f32;

        for _ in 0..cfg.max_lifetime {
            let node_x = pos_x.floor() as usize;
            let node_z = pos_z.floor() as usize;
            if node_x >= width - 1 || node_z >= height - 1 {
                break;
            }
            let off_x = pos_x - node_x as f32;
            let off_z = pos_z - node_z as f32;

            let (old_h, grad_x, grad_z) =
                sample_height_and_grad(&grid, width, node_x, node_z, off_x, off_z);

            // Blend previous direction with downhill gradient.
            dir_x = dir_x * inertia - grad_x * (1.0 - inertia);
            dir_z = dir_z * inertia - grad_z * (1.0 - inertia);

            let len = (dir_x * dir_x + dir_z * dir_z).sqrt();
            if len < 1e-6 {
                // Flat surface: stop immediately if carrying nothing, otherwise pick random drift.
                if sediment <= 0.0 {
                    break;
                }
                let angle = rng.next_f32() * std::f32::consts::TAU;
                dir_x = angle.cos();
                dir_z = angle.sin();
            } else {
                dir_x /= len;
                dir_z /= len;
            }

            let new_x = pos_x + dir_x;
            let new_z = pos_z + dir_z;
            if new_x < 0.0
                || new_z < 0.0
                || new_x >= (width - 1) as f32
                || new_z >= (height - 1) as f32
            {
                break;
            }

            let n_node_x = new_x.floor() as usize;
            let n_node_z = new_z.floor() as usize;
            let (new_h, _, _) = sample_height_and_grad(
                &grid,
                width,
                n_node_x,
                n_node_z,
                new_x - n_node_x as f32,
                new_z - n_node_z as f32,
            );
            let delta_h = new_h - old_h;

            let capacity = ((-delta_h).max(min_cap)) * speed * water * cap_factor;

            if sediment > capacity || delta_h > 0.0 {
                let desired = if delta_h > 0.0 {
                    delta_h.min(sediment)
                } else {
                    (sediment - capacity) * deposit_speed
                };
                if desired > 0.0 {
                    let w00 = (1.0 - off_x) * (1.0 - off_z);
                    let w10 = off_x * (1.0 - off_z);
                    let w01 = (1.0 - off_x) * off_z;
                    let w11 = off_x * off_z;
                    let mut deposited_actual = 0.0f32;
                    for &(ix, iz, w) in &[
                        (node_x, node_z, w00),
                        (node_x + 1, node_z, w10),
                        (node_x, node_z + 1, w01),
                        (node_x + 1, node_z + 1, w11),
                    ] {
                        let idx = iz * width + ix;
                        let add = desired * w;
                        let prev = grid[idx];
                        let next = (prev + add).min(max_h);
                        grid[idx] = next;
                        deposited_actual += next - prev;
                    }
                    sediment = (sediment - deposited_actual).max(0.0);
                    total_deposited += f64::from(deposited_actual);
                }
            } else if delta_h < 0.0 {
                let desired_erode = ((capacity - sediment) * erode_speed).min(-delta_h);
                if desired_erode > 0.0 {
                    let mut eroded_actual = 0.0f32;
                    for &(dx, dz, w) in &brush.offsets {
                        let ix = node_x as i32 + dx;
                        let iz = node_z as i32 + dz;
                        if ix >= 0 && iz >= 0 && (ix as usize) < width && (iz as usize) < height {
                            let idx = (iz as usize) * width + (ix as usize);
                            let sub = desired_erode * w;
                            let prev = grid[idx];
                            let next = (prev - sub).max(min_h);
                            grid[idx] = next;
                            eroded_actual += prev - next;
                        }
                    }
                    sediment += eroded_actual;
                    total_eroded += f64::from(eroded_actual);
                }
            }

            speed = (speed * speed - delta_h * gravity)
                .max(0.01)
                .sqrt()
                .min(32.0);
            water *= 1.0 - evaporate_speed;
            pos_x = new_x;
            pos_z = new_z;

            if water < 1e-4 {
                break;
            }
        }
    }

    let mass_after: f64 = grid.iter().map(|&h| f64::from(h)).sum();
    let max_slope_after = max_grid_slope_deg(&grid, width, height, cell_size);
    heightmap.write_contiguous_f32(&grid, width, height, min_c);

    ErosionStats {
        total_eroded_m: total_eroded,
        total_deposited_m: total_deposited,
        mass_before_m: mass_before,
        mass_after_m: mass_after,
        max_slope_before_deg: max_slope_before,
        max_slope_after_deg: max_slope_after,
        steps_executed: u64::from(cfg.droplet_count),
    }
}

/// Apply deterministic, mass-conserving thermal erosion (talus-angle relaxation) in place.
pub fn erode_thermal(heightmap: &mut TiledHeightmap, cfg: &ThermalErosionConfig) -> ErosionStats {
    let Some((mut grid, width, height, min_c)) = heightmap.extract_contiguous_f32() else {
        return ErosionStats::default();
    };
    if width < 2 || height < 2 || cfg.iterations == 0 {
        return ErosionStats::default();
    }

    let cell_size = heightmap.spec.cell_size_m();
    let talus_rad = cfg.talus_angle_deg.clamp(1.0, 89.0).to_radians();
    let talus_h = cell_size * talus_rad.tan();
    let rate = cfg.rate.clamp(0.0, 0.5);

    let mass_before: f64 = grid.iter().map(|&h| f64::from(h)).sum();
    let max_slope_before = max_grid_slope_deg(&grid, width, height, cell_size);

    let neighbors_4: [(isize, isize, f32); 4] =
        [(-1, 0, 1.0), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0)];
    let neighbors_8: [(isize, isize, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, SQRT_2),
        (1, -1, SQRT_2),
        (-1, 1, SQRT_2),
        (1, 1, SQRT_2),
    ];
    let offsets: &[(isize, isize, f32)] = if cfg.use_8_neighbors {
        &neighbors_8
    } else {
        &neighbors_4
    };

    let mut deltas = vec![0.0f32; grid.len()];
    let mut total_moved = 0.0f64;

    for _ in 0..cfg.iterations {
        deltas.fill(0.0);
        for z in 0..height {
            for x in 0..width {
                let idx = z * width + x;
                let hc = grid[idx];
                let mut max_excess = 0.0f32;
                let mut sum_excess = 0.0f32;
                let mut lower = [(0usize, 0.0f32); 8];
                let mut lower_count = 0usize;

                for &(dx, dz, dist_mult) in offsets {
                    let nx = x as isize + dx;
                    let nz = z as isize + dz;
                    if nx < 0 || nz < 0 || (nx as usize) >= width || (nz as usize) >= height {
                        continue;
                    }
                    let nidx = (nz as usize) * width + (nx as usize);
                    let excess = (hc - grid[nidx]) - talus_h * dist_mult;
                    if excess > 0.0 {
                        max_excess = max_excess.max(excess);
                        sum_excess += excess;
                        lower[lower_count] = (nidx, excess);
                        lower_count += 1;
                    }
                }

                if lower_count > 0 && sum_excess > 0.0 {
                    // Transfer fraction `rate * max_excess` proportionally to excess slopes.
                    let move_total = rate * max_excess;
                    deltas[idx] -= move_total;
                    total_moved += f64::from(move_total);
                    for &(nidx, excess) in &lower[..lower_count] {
                        deltas[nidx] += move_total * (excess / sum_excess);
                    }
                }
            }
        }
        for (h, &d) in grid.iter_mut().zip(deltas.iter()) {
            *h += d;
        }
    }

    let mass_after: f64 = grid.iter().map(|&h| f64::from(h)).sum();
    let max_slope_after = max_grid_slope_deg(&grid, width, height, cell_size);
    heightmap.write_contiguous_f32(&grid, width, height, min_c);

    ErosionStats {
        total_eroded_m: total_moved,
        total_deposited_m: total_moved,
        mass_before_m: mass_before,
        mass_after_m: mass_after,
        max_slope_before_deg: max_slope_before,
        max_slope_after_deg: max_slope_after,
        steps_executed: u64::from(cfg.iterations),
    }
}

#[inline]
fn sample_height_and_grad(
    grid: &[f32],
    width: usize,
    x: usize,
    z: usize,
    fx: f32,
    fz: f32,
) -> (f32, f32, f32) {
    let i00 = z * width + x;
    let h00 = grid[i00];
    let h10 = grid[i00 + 1];
    let h01 = grid[i00 + width];
    let h11 = grid[i00 + width + 1];

    let grad_x = (h10 - h00) * (1.0 - fz) + (h11 - h01) * fz;
    let grad_z = (h01 - h00) * (1.0 - fx) + (h11 - h10) * fx;
    let h = h00 * (1.0 - fx) * (1.0 - fz)
        + h10 * fx * (1.0 - fz)
        + h01 * (1.0 - fx) * fz
        + h11 * fx * fz;
    (h, grad_x, grad_z)
}

fn max_grid_slope_deg(grid: &[f32], width: usize, height: usize, cell_size: f32) -> f32 {
    if cell_size <= 0.0 {
        return 0.0;
    }
    let mut max_tan = 0.0f32;
    for z in 0..height {
        for x in 0..width {
            let hc = grid[z * width + x];
            if x + 1 < width {
                let t = (hc - grid[z * width + x + 1]).abs() / cell_size;
                max_tan = max_tan.max(t);
            }
            if z + 1 < height {
                let t = (hc - grid[(z + 1) * width + x]).abs() / cell_size;
                max_tan = max_tan.max(t);
            }
        }
    }
    max_tan.atan().to_degrees()
}
