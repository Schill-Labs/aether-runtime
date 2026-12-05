//! Water System: multi-band Gerstner spectral ocean waves, Catmull-Rom spline river channels,
//! and multi-pontoon Archimedes buoyancy physics.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Single directional Gerstner wave band.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OceanWaveBand {
    pub dir_xz: [f32; 2],
    pub amplitude: f32,
    pub wavelength: f32,
    pub steepness: f32,
    pub speed: f32,
}

impl OceanWaveBand {
    pub fn normalized_dir(&self) -> [f32; 2] {
        let len = (self.dir_xz[0] * self.dir_xz[0] + self.dir_xz[1] * self.dir_xz[1]).sqrt();
        if len > 1.0e-5 {
            [self.dir_xz[0] / len, self.dir_xz[1] / len]
        } else {
            [1.0, 0.0]
        }
    }
}

/// Beaufort-inspired sea state presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SeaStatePreset {
    CalmLagoon,
    CoastalSwell,
    OpenOcean,
    StormySea,
}

impl SeaStatePreset {
    pub const ALL: [Self; 4] = [
        Self::CalmLagoon,
        Self::CoastalSwell,
        Self::OpenOcean,
        Self::StormySea,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CalmLagoon => "Calm",
            Self::CoastalSwell => "Coastal",
            Self::OpenOcean => "Ocean",
            Self::StormySea => "Storm",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "calm" | "calm_lagoon" | "lagoon" => Self::CalmLagoon,
            "coastal" | "coastal_swell" | "swell" => Self::CoastalSwell,
            "storm" | "stormy" | "stormy_sea" => Self::StormySea,
            _ => Self::OpenOcean,
        }
    }
}

/// Ocean surface configuration with spectral Gerstner wave bands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OceanConfig {
    pub base_height: f32,
    pub wind_dir_xz: [f32; 2],
    pub wind_speed: f32,
    pub choppiness: f32,
    pub bands: Vec<OceanWaveBand>,
}

impl OceanConfig {
    pub fn from_preset(preset: SeaStatePreset) -> Self {
        match preset {
            SeaStatePreset::CalmLagoon => Self {
                base_height: 0.0,
                wind_dir_xz: [0.85, 0.52],
                wind_speed: 3.0,
                choppiness: 0.35,
                bands: vec![
                    OceanWaveBand { dir_xz: [0.9, 0.43], amplitude: 0.06, wavelength: 14.0, steepness: 0.25, speed: 1.1 },
                    OceanWaveBand { dir_xz: [0.4, 0.91], amplitude: 0.04, wavelength: 8.5, steepness: 0.22, speed: 1.4 },
                    OceanWaveBand { dir_xz: [-0.6, 0.8], amplitude: 0.025, wavelength: 4.2, steepness: 0.18, speed: 1.8 },
                    OceanWaveBand { dir_xz: [0.98, -0.2], amplitude: 0.015, wavelength: 2.3, steepness: 0.15, speed: 2.2 },
                ],
            },
            SeaStatePreset::CoastalSwell => Self {
                base_height: 0.0,
                wind_dir_xz: [0.92, 0.39],
                wind_speed: 8.5,
                choppiness: 0.65,
                bands: vec![
                    OceanWaveBand { dir_xz: [0.94, 0.34], amplitude: 0.38, wavelength: 28.0, steepness: 0.45, speed: 1.4 },
                    OceanWaveBand { dir_xz: [0.72, 0.69], amplitude: 0.22, wavelength: 15.0, steepness: 0.40, speed: 1.8 },
                    OceanWaveBand { dir_xz: [0.35, 0.93], amplitude: 0.12, wavelength: 7.5, steepness: 0.35, speed: 2.3 },
                    OceanWaveBand { dir_xz: [-0.25, 0.96], amplitude: 0.07, wavelength: 4.0, steepness: 0.28, speed: 2.9 },
                ],
            },
            SeaStatePreset::OpenOcean => Self {
                base_height: 0.0,
                wind_dir_xz: [0.8, 0.6],
                wind_speed: 14.0,
                choppiness: 0.85,
                bands: vec![
                    OceanWaveBand { dir_xz: [0.82, 0.57], amplitude: 0.85, wavelength: 46.0, steepness: 0.58, speed: 1.8 },
                    OceanWaveBand { dir_xz: [0.55, 0.83], amplitude: 0.48, wavelength: 24.0, steepness: 0.52, speed: 2.2 },
                    OceanWaveBand { dir_xz: [0.96, -0.28], amplitude: 0.28, wavelength: 13.0, steepness: 0.46, speed: 2.7 },
                    OceanWaveBand { dir_xz: [-0.32, 0.94], amplitude: 0.15, wavelength: 6.8, steepness: 0.38, speed: 3.3 },
                    OceanWaveBand { dir_xz: [0.71, -0.70], amplitude: 0.08, wavelength: 3.4, steepness: 0.30, speed: 4.0 },
                ],
            },
            SeaStatePreset::StormySea => Self {
                base_height: 0.0,
                wind_dir_xz: [0.76, 0.65],
                wind_speed: 26.0,
                choppiness: 1.15,
                bands: vec![
                    OceanWaveBand { dir_xz: [0.78, 0.62], amplitude: 1.95, wavelength: 62.0, steepness: 0.72, speed: 2.5 },
                    OceanWaveBand { dir_xz: [0.45, 0.89], amplitude: 1.15, wavelength: 32.0, steepness: 0.66, speed: 3.0 },
                    OceanWaveBand { dir_xz: [0.95, -0.31], amplitude: 0.65, wavelength: 16.0, steepness: 0.58, speed: 3.6 },
                    OceanWaveBand { dir_xz: [-0.40, 0.91], amplitude: 0.35, wavelength: 8.5, steepness: 0.50, speed: 4.4 },
                    OceanWaveBand { dir_xz: [0.64, -0.76], amplitude: 0.18, wavelength: 4.2, steepness: 0.42, speed: 5.2 },
                    OceanWaveBand { dir_xz: [-0.88, -0.47], amplitude: 0.10, wavelength: 2.4, steepness: 0.35, speed: 6.1 },
                ],
            },
        }
    }
}

impl Default for OceanConfig {
    fn default() -> Self {
        Self::from_preset(SeaStatePreset::CoastalSwell)
    }
}

/// Point sample on a water surface.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterSample {
    pub height: f32,
    pub normal: [f32; 3],
    pub velocity: [f32; 3],
    pub foam: f32,
    pub depth: f32,
}

impl Default for WaterSample {
    fn default() -> Self {
        Self {
            height: 0.0,
            normal: [0.0, 1.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
            foam: 0.0,
            depth: 10.0,
        }
    }
}

/// Control point along a spline river channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverControlPoint {
    pub position: [f32; 3],
    pub width: f32,
    pub depth: f32,
    pub flow_speed: f32,
}

/// Catmull-Rom spline river channel with bank falloff and downstream flow velocity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverSpline {
    pub name: String,
    pub points: Vec<RiverControlPoint>,
}

impl RiverSpline {
    pub fn default_winding_river() -> Self {
        Self {
            name: "AlpineRiver".to_string(),
            points: vec![
                RiverControlPoint { position: [-40.0, 2.4, -20.0], width: 8.0, depth: 2.2, flow_speed: 2.6 },
                RiverControlPoint { position: [-15.0, 1.8, -6.0], width: 9.5, depth: 2.5, flow_speed: 2.4 },
                RiverControlPoint { position: [10.0, 1.2, 8.0], width: 11.0, depth: 2.8, flow_speed: 2.1 },
                RiverControlPoint { position: [40.0, 0.6, 22.0], width: 14.0, depth: 3.2, flow_speed: 1.8 },
            ],
        }
    }

    /// Evaluate position, tangent, width, depth, and flow speed at normalized `t` in `[0, 1]`.
    pub fn sample_point(&self, t: f32) -> (Vec3, Vec3, f32, f32, f32) {
        if self.points.is_empty() {
            return (Vec3::ZERO, Vec3::X, 6.0, 2.0, 1.0);
        }
        if self.points.len() == 1 {
            let p = self.points[0];
            return (Vec3::from_array(p.position), Vec3::X, p.width, p.depth, p.flow_speed);
        }
        let segs = (self.points.len() - 1) as f32;
        let scaled = t.clamp(0.0, 1.0) * segs;
        let seg = (scaled.floor() as usize).min(self.points.len() - 2);
        let u = scaled - seg as f32;

        let i0 = seg.saturating_sub(1);
        let i1 = seg;
        let i2 = (seg + 1).min(self.points.len() - 1);
        let i3 = (seg + 2).min(self.points.len() - 1);

        let p0 = Vec3::from_array(self.points[i0].position);
        let p1 = Vec3::from_array(self.points[i1].position);
        let p2 = Vec3::from_array(self.points[i2].position);
        let p3 = Vec3::from_array(self.points[i3].position);

        let u2 = u * u;
        let u3 = u2 * u;
        let pos = 0.5
            * ((2.0 * p1)
                + (-p0 + p2) * u
                + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2
                + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3);
        let tangent = 0.5
            * ((-p0 + p2)
                + 2.0 * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u
                + 3.0 * (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u2);
        let tangent = tangent.try_normalize().unwrap_or(Vec3::X);

        let w = self.points[i1].width + (self.points[i2].width - self.points[i1].width) * u;
        let d = self.points[i1].depth + (self.points[i2].depth - self.points[i1].depth) * u;
        let f = self.points[i1].flow_speed + (self.points[i2].flow_speed - self.points[i1].flow_speed) * u;
        (pos, tangent, w.max(0.5), d.max(0.2), f.max(0.0))
    }

    /// Sample river water at world `(x, z)` if within the channel half-width.
    pub fn sample_at_xz(&self, x: f32, z: f32, time_s: f32) -> Option<WaterSample> {
        if self.points.len() < 2 {
            return None;
        }
        let samples = (self.points.len() * 8).clamp(16, 128);
        let mut best_dist_sq = f32::INFINITY;
        let mut best = None;
        for i in 0..=samples {
            let t = i as f32 / samples as f32;
            let (pos, tangent, width, depth, flow) = self.sample_point(t);
            let dx = x - pos.x;
            let dz = z - pos.z;
            let dist_sq = dx * dx + dz * dz;
            if dist_sq < best_dist_sq {
                best_dist_sq = dist_sq;
                best = Some((pos, tangent, width, depth, flow, t));
            }
        }
        let (pos, tangent, width, depth, flow, t) = best?;
        let half_w = width * 0.5;
        let dist = best_dist_sq.sqrt();
        if dist > half_w {
            return None;
        }
        let bank_ratio = (dist / half_w).clamp(0.0, 1.0);
        let bank_falloff = (1.0 - bank_ratio * bank_ratio).max(0.0);
        let ripple = ((t * 42.0 - time_s * flow * 2.5).sin() * 0.035 + (x * 0.7 + z * 0.5 - time_s * 3.0).cos() * 0.02)
            * bank_falloff;
        let foam = ((bank_ratio - 0.65).max(0.0) / 0.35 + (flow - 2.0).max(0.0) * 0.15).clamp(0.0, 1.0);
        let vel = tangent * (flow * (0.4 + 0.6 * bank_falloff));
        let normal = Vec3::new(
            (x * 0.7 - time_s * 2.0).cos() * 0.04,
            1.0,
            (z * 0.7 - time_s * 2.0).sin() * 0.04,
        )
        .normalize();
        Some(WaterSample {
            height: pos.y + ripple,
            normal: normal.to_array(),
            velocity: vel.to_array(),
            foam,
            depth: depth * bank_falloff.max(0.1),
        })
    }
}

/// Unified water world supporting a spectral ocean plus arbitrary spline river channels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WaterWorld {
    pub ocean: Option<OceanConfig>,
    pub rivers: Vec<RiverSpline>,
}

impl WaterWorld {
    pub fn with_ocean(preset: SeaStatePreset) -> Self {
        Self {
            ocean: Some(OceanConfig::from_preset(preset)),
            rivers: Vec::new(),
        }
    }

    pub fn sample_ocean(&self, x: f32, z: f32, time_s: f32) -> WaterSample {
        let Some(cfg) = &self.ocean else {
            return WaterSample::default();
        };
        let mut height = cfg.base_height;
        let mut d_dx = 0.0f32;
        let mut d_dz = 0.0f32;
        let mut vx = cfg.wind_dir_xz[0] * cfg.wind_speed * 0.06;
        let mut vz = cfg.wind_dir_xz[1] * cfg.wind_speed * 0.06;
        let mut jacobian = 1.0f32;
        let band_scale = 1.0 / (cfg.bands.len().max(1) as f32);

        for band in &cfg.bands {
            let dir = band.normalized_dir();
            let k = TAU / band.wavelength.max(0.25);
            let phase = k * (dir[0] * x + dir[1] * z) - band.speed * time_s;
            let (s, c) = phase.sin_cos();
            let amp = band.amplitude;
            let q = (band.steepness * cfg.choppiness * band_scale).clamp(0.0, 0.95);

            height += amp * s;
            let slope_mag = k * amp * c;
            d_dx += dir[0] * slope_mag;
            d_dz += dir[1] * slope_mag;
            vx += dir[0] * amp * band.speed * c * 0.35;
            vz += dir[1] * amp * band.speed * c * 0.35;
            jacobian -= q * k * amp * s;
        }

        let normal = Vec3::new(-d_dx, 1.0, -d_dz).try_normalize().unwrap_or(Vec3::Y);
        let foam = ((0.82 - jacobian) * 1.8).clamp(0.0, 1.0);
        WaterSample {
            height,
            normal: normal.to_array(),
            velocity: [vx, 0.0, vz],
            foam,
            depth: 40.0,
        }
    }

    /// Sample water height, normal, flow velocity, and foam at `(x, z, time_s)`.
    /// River channels override ocean height where elevated above the sea surface.
    pub fn sample(&self, x: f32, z: f32, time_s: f32) -> WaterSample {
        let mut best = self.sample_ocean(x, z, time_s);
        let mut has_ocean = self.ocean.is_some();
        for river in &self.rivers {
            if let Some(rs) = river.sample_at_xz(x, z, time_s) {
                if !has_ocean || rs.height >= best.height {
                    best = rs;
                    has_ocean = true;
                }
            }
        }
        best
    }
}

/// Single buoyancy sample pontoon attached to a floating rigid body.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuoyancyPontoon {
    pub local_offset: [f32; 3],
    pub volume_m3: f32,
    pub radius: f32,
}

/// Multi-pontoon Archimedes buoyant body (boats, crates, debris, amphibious vehicles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuoyancyBody {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
    pub mass: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub water_density: f32,
    pub pontoons: Vec<BuoyancyPontoon>,
    pub submerged_fraction: f32,
}

impl Default for BuoyancyBody {
    fn default() -> Self {
        Self::default_boat([0.0, 0.5, 0.0])
    }
}

impl BuoyancyBody {
    pub fn default_boat(position: [f32; 3]) -> Self {
        Self {
            position,
            velocity: [0.0; 3],
            angular_velocity: [0.0; 3],
            mass: 480.0,
            linear_drag: 2.2,
            angular_drag: 3.0,
            water_density: 1025.0,
            pontoons: vec![
                BuoyancyPontoon { local_offset: [-1.0, -0.25, -1.6], volume_m3: 0.25, radius: 0.35 },
                BuoyancyPontoon { local_offset: [1.0, -0.25, -1.6], volume_m3: 0.25, radius: 0.35 },
                BuoyancyPontoon { local_offset: [-1.0, -0.25, 1.6], volume_m3: 0.25, radius: 0.35 },
                BuoyancyPontoon { local_offset: [1.0, -0.25, 1.6], volume_m3: 0.25, radius: 0.35 },
            ],
            submerged_fraction: 0.0,
        }
    }

    /// Advance buoyant rigid body by `dt` seconds against `WaterWorld`.
    pub fn step(&mut self, world: &WaterWorld, time_s: f32, dt: f32) {
        let dt = dt.clamp(1.0e-4, 0.05);
        let mass = self.mass.max(1.0);
        let g = 9.81f32;

        let mut pos = Vec3::from_array(self.position);
        let mut vel = Vec3::from_array(self.velocity);
        let mut ang_vel = Vec3::from_array(self.angular_velocity);

        let mut total_force = Vec3::new(0.0, -mass * g, 0.0);
        let mut total_torque = Vec3::ZERO;
        let mut sub_sum = 0.0f32;
        let n_pontoons = self.pontoons.len().max(1) as f32;

        for p in &self.pontoons {
            let offset = Vec3::from_array(p.local_offset);
            let wp = pos + offset;
            let sample = world.sample(wp.x, wp.z, time_s);
            let sub_depth = sample.height - (wp.y - p.radius);
            let sub = (sub_depth / (2.0 * p.radius.max(0.05))).clamp(0.0, 1.0);
            sub_sum += sub;

            if sub > 0.0 {
                let displaced_vol = p.volume_m3.max(0.01) * sub;
                let buoyant_f = Vec3::new(0.0, self.water_density * g * displaced_vol, 0.0);
                let water_vel = Vec3::from_array(sample.velocity);
                let rel_vel = vel - water_vel;
                let drag_f = -rel_vel * (self.linear_drag * sub * (mass / n_pontoons));
                let f = buoyant_f + drag_f;
                total_force += f;
                total_torque += offset.cross(f);
            }
        }

        self.submerged_fraction = (sub_sum / n_pontoons).clamp(0.0, 1.0);

        let accel = total_force / mass;
        vel += accel * dt;
        // Mild air drag for numerical stability
        vel *= (1.0 - 0.15 * dt).max(0.0);
        pos += vel * dt;

        let inertia = (mass * 1.2).max(1.0);
        ang_vel += (total_torque / inertia) * dt;
        ang_vel *= (1.0 - (self.angular_drag * (0.25 + self.submerged_fraction)) * dt).max(0.0);

        self.position = pos.to_array();
        self.velocity = vel.to_array();
        self.angular_velocity = ang_vel.to_array();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gerstner_ocean_waves_oscillate_with_valid_normals_and_foam() {
        let world = WaterWorld::with_ocean(SeaStatePreset::StormySea);
        let s0 = world.sample(5.0, 8.0, 0.0);
        let s1 = world.sample(5.0, 8.0, 1.25);
        assert!((s0.height - s1.height).abs() > 0.05, "wave height should animate over time");
        let n_len = Vec3::from_array(s1.normal).length();
        assert!((n_len - 1.0).abs() < 1.0e-3, "normal must be unit length");
        assert!(s1.normal[1] > 0.0, "normal must point upward");
        assert!((0.0..=1.0).contains(&s1.foam));
    }

    #[test]
    fn river_spline_contains_centerline_and_flows_downstream() {
        let mut world = WaterWorld::with_ocean(SeaStatePreset::CalmLagoon);
        world.rivers.push(RiverSpline::default_winding_river());
        let on_river = world.rivers[0].sample_at_xz(-15.0, -6.0, 0.5);
        assert!(on_river.is_some(), "centerline control point must be inside river");
        let rs = on_river.unwrap();
        assert!(rs.velocity[0] > 0.5, "river should flow downstream along +X");
        assert!(world.rivers[0].sample_at_xz(200.0, 200.0, 0.5).is_none());
    }

    #[test]
    fn buoyancy_body_reaches_floating_equilibrium() {
        let world = WaterWorld::with_ocean(SeaStatePreset::CoastalSwell);
        let mut boat = BuoyancyBody::default_boat([0.0, 1.2, 0.0]);
        for step in 0..240 {
            boat.step(&world, step as f32 * (1.0 / 60.0), 1.0 / 60.0);
        }
        assert!(boat.position[1].is_finite() && boat.position[1].abs() < 2.0, "boat should float near water line, got y={}", boat.position[1]);
        assert!(boat.submerged_fraction > 0.05 && boat.submerged_fraction < 0.99, "expected partial submersion, got {}", boat.submerged_fraction);
    }
}
