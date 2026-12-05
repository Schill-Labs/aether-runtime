//! Dynamic real-life weather, astronomical time-of-day, 3D turbulent wind fields,
//! precipitation & surface wetness/snow accumulation, and lightning/thunder simulation.

use glam::Vec3;
use std::f32::consts::TAU;

/// Real-world weather biome presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherPreset {
    Clear,
    PartlyCloudy,
    Overcast,
    Rain,
    Thunderstorm,
    Snow,
    Blizzard,
    Fog,
    Sandstorm,
}

impl WeatherPreset {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "clear" | "sunny" => Some(Self::Clear),
            "partly_cloudy" | "partlycloudy" | "cloudy" => Some(Self::PartlyCloudy),
            "overcast" => Some(Self::Overcast),
            "rain" | "rainy" => Some(Self::Rain),
            "thunderstorm" | "storm" => Some(Self::Thunderstorm),
            "snow" | "snowy" => Some(Self::Snow),
            "blizzard" => Some(Self::Blizzard),
            "fog" | "foggy" | "mist" => Some(Self::Fog),
            "sandstorm" | "dust" => Some(Self::Sandstorm),
            _ => None,
        }
    }

    pub fn target_profile(self) -> WeatherProfile {
        match self {
            Self::Clear => WeatherProfile {
                cloud_coverage: 0.12,
                cloud_density: 0.35,
                fog_density: 0.002,
                fog_height_falloff: 0.12,
                fog_color: [0.68, 0.78, 0.92],
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                wind_speed: 2.5,
                gust_strength: 1.2,
                lightning_rate_hz: 0.0,
                temperature_c: 22.0,
                humidity: 0.35,
            },
            Self::PartlyCloudy => WeatherProfile {
                cloud_coverage: 0.48,
                cloud_density: 0.65,
                fog_density: 0.004,
                fog_height_falloff: 0.10,
                fog_color: [0.66, 0.74, 0.86],
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                wind_speed: 4.5,
                gust_strength: 2.5,
                lightning_rate_hz: 0.0,
                temperature_c: 19.0,
                humidity: 0.50,
            },
            Self::Overcast => WeatherProfile {
                cloud_coverage: 0.86,
                cloud_density: 0.90,
                fog_density: 0.010,
                fog_height_falloff: 0.08,
                fog_color: [0.52, 0.56, 0.62],
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                wind_speed: 6.0,
                gust_strength: 3.0,
                lightning_rate_hz: 0.0,
                temperature_c: 14.0,
                humidity: 0.75,
            },
            Self::Rain => WeatherProfile {
                cloud_coverage: 0.92,
                cloud_density: 1.05,
                fog_density: 0.018,
                fog_height_falloff: 0.06,
                fog_color: [0.40, 0.45, 0.52],
                rain_intensity: 0.72,
                snow_intensity: 0.0,
                wind_speed: 9.5,
                gust_strength: 5.5,
                lightning_rate_hz: 0.02,
                temperature_c: 11.0,
                humidity: 0.92,
            },
            Self::Thunderstorm => WeatherProfile {
                cloud_coverage: 0.98,
                cloud_density: 1.35,
                fog_density: 0.028,
                fog_height_falloff: 0.05,
                fog_color: [0.24, 0.28, 0.36],
                rain_intensity: 1.0,
                snow_intensity: 0.0,
                wind_speed: 18.0,
                gust_strength: 12.0,
                lightning_rate_hz: 0.18,
                temperature_c: 9.0,
                humidity: 0.98,
            },
            Self::Snow => WeatherProfile {
                cloud_coverage: 0.82,
                cloud_density: 0.85,
                fog_density: 0.016,
                fog_height_falloff: 0.07,
                fog_color: [0.76, 0.82, 0.90],
                rain_intensity: 0.0,
                snow_intensity: 0.65,
                wind_speed: 5.0,
                gust_strength: 3.0,
                lightning_rate_hz: 0.0,
                temperature_c: -4.0,
                humidity: 0.80,
            },
            Self::Blizzard => WeatherProfile {
                cloud_coverage: 1.0,
                cloud_density: 1.25,
                fog_density: 0.055,
                fog_height_falloff: 0.04,
                fog_color: [0.78, 0.83, 0.90],
                rain_intensity: 0.0,
                snow_intensity: 1.0,
                wind_speed: 24.0,
                gust_strength: 15.0,
                lightning_rate_hz: 0.0,
                temperature_c: -14.0,
                humidity: 0.90,
            },
            Self::Fog => WeatherProfile {
                cloud_coverage: 0.65,
                cloud_density: 0.70,
                fog_density: 0.075,
                fog_height_falloff: 0.18,
                fog_color: [0.68, 0.72, 0.76],
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                wind_speed: 1.5,
                gust_strength: 0.6,
                lightning_rate_hz: 0.0,
                temperature_c: 8.0,
                humidity: 0.96,
            },
            Self::Sandstorm => WeatherProfile {
                cloud_coverage: 0.40,
                cloud_density: 0.60,
                fog_density: 0.068,
                fog_height_falloff: 0.09,
                fog_color: [0.76, 0.56, 0.34],
                rain_intensity: 0.0,
                snow_intensity: 0.0,
                wind_speed: 22.0,
                gust_strength: 14.0,
                lightning_rate_hz: 0.01,
                temperature_c: 39.0,
                humidity: 0.12,
            },
        }
    }
}

/// Continuously blendable physical atmosphere & weather parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherProfile {
    pub cloud_coverage: f32,
    pub cloud_density: f32,
    pub fog_density: f32,
    pub fog_height_falloff: f32,
    pub fog_color: [f32; 3],
    pub rain_intensity: f32,
    pub snow_intensity: f32,
    pub wind_speed: f32,
    pub gust_strength: f32,
    pub lightning_rate_hz: f32,
    pub temperature_c: f32,
    pub humidity: f32,
}

impl WeatherProfile {
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let a = t.clamp(0.0, 1.0);
        let l = |x: f32, y: f32| x + (y - x) * a;
        Self {
            cloud_coverage: l(self.cloud_coverage, other.cloud_coverage),
            cloud_density: l(self.cloud_density, other.cloud_density),
            fog_density: l(self.fog_density, other.fog_density),
            fog_height_falloff: l(self.fog_height_falloff, other.fog_height_falloff),
            fog_color: [
                l(self.fog_color[0], other.fog_color[0]),
                l(self.fog_color[1], other.fog_color[1]),
                l(self.fog_color[2], other.fog_color[2]),
            ],
            rain_intensity: l(self.rain_intensity, other.rain_intensity),
            snow_intensity: l(self.snow_intensity, other.snow_intensity),
            wind_speed: l(self.wind_speed, other.wind_speed),
            gust_strength: l(self.gust_strength, other.gust_strength),
            lightning_rate_hz: l(self.lightning_rate_hz, other.lightning_rate_hz),
            temperature_c: l(self.temperature_c, other.temperature_c),
            humidity: l(self.humidity, other.humidity),
        }
    }
}

/// Astronomical time-of-day lighting output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolarState {
    /// Unit vector pointing toward the sun (Y-up, +Z south, +X east).
    pub sun_direction: [f32; 3],
    /// Linear sun RGB color adjusted for Rayleigh/Mie atmospheric optical airmass.
    pub sun_color: [f32; 3],
    /// Physical directional illuminance scale (attenuated by clouds and elevation).
    pub sun_intensity: f32,
    /// Unit vector pointing toward the moon (opposite solar ecliptic phase).
    pub moon_direction: [f32; 3],
    /// Linear moon intensity when sun is below horizon.
    pub moon_intensity: f32,
    /// Sky zenith tint in linear RGB.
    pub sky_zenith: [f32; 3],
    /// Sky horizon tint in linear RGB.
    pub sky_horizon: [f32; 3],
    /// Recommended IBL intensity.
    pub ibl_intensity: f32,
    /// Solar elevation angle in degrees `[-90, 90]`.
    pub elevation_deg: f32,
}

/// Physical astronomical clock computing solar & lunar arcs from latitude, day-of-year, and hour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeOfDay {
    /// Local solar hour in `[0.0, 24.0)`.
    pub hour: f32,
    /// Latitude in degrees `[-89.0, 89.0]` (default 37.7°N San Francisco).
    pub latitude_deg: f32,
    /// Day of year `1..=365` (default 172 = summer solstice).
    pub day_of_year: u16,
    /// Simulation speed in game-hours per real-second (`0.0` = frozen).
    pub hours_per_second: f32,
}

impl Default for TimeOfDay {
    fn default() -> Self {
        Self {
            hour: 10.5,
            latitude_deg: 37.7,
            day_of_year: 172,
            hours_per_second: 0.0,
        }
    }
}

impl TimeOfDay {
    pub fn advance(&mut self, dt_seconds: f32) {
        if dt_seconds.is_finite() && dt_seconds > 0.0 && self.hours_per_second != 0.0 {
            self.hour = (self.hour + self.hours_per_second * dt_seconds).rem_euclid(24.0);
        }
    }

    /// Evaluate solar/lunar directions and optical-airmass sky/sun colors.
    pub fn evaluate(&self, cloud_coverage: f32) -> SolarState {
        let lat = self.latitude_deg.clamp(-89.0, 89.0).to_radians();
        let day = self.day_of_year.clamp(1, 365) as f32;
        // Solar declination (Cooper's equation).
        let decl = (23.44_f32.to_radians()) * ((TAU / 365.0) * (day - 81.0)).sin();
        // Hour angle: 0 at solar noon (12:00), -PI/2 at 06:00, +PI/2 at 18:00.
        let h_rad = ((self.hour.rem_euclid(24.0) - 12.0) / 24.0) * TAU;

        let sin_alt = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * h_rad.cos()).clamp(-1.0, 1.0);
        let alt = sin_alt.asin();
        let cos_alt = alt.cos().max(1.0e-4);
        let sin_az = (-decl.cos() * h_rad.sin() / cos_alt).clamp(-1.0, 1.0);
        let cos_az = ((decl.sin() - lat.sin() * sin_alt) / (lat.cos().max(1.0e-4) * cos_alt)).clamp(-1.0, 1.0);
        let az = sin_az.atan2(cos_az);

        // Engine basis: +Y up, +X east, -Z north.
        let sun_dir = Vec3::new(
            cos_alt * az.sin(),
            sin_alt,
            -cos_alt * az.cos(),
        )
        .normalize_or_zero();
        let sun_dir = if sun_dir.length_squared() < 1.0e-5 {
            Vec3::Y
        } else {
            sun_dir
        };
        let moon_dir = Vec3::new(-sun_dir.x, (-sun_dir.y).max(0.15), -sun_dir.z).normalize();

        let elev_deg = alt.to_degrees();
        let cloud_atten = 1.0 - cloud_coverage.clamp(0.0, 1.0) * 0.72;

        // Kasten-Young optical airmass for physical sunset reddening.
        let day_factor = ((elev_deg + 4.0) / 14.0).clamp(0.0, 1.0);
        let airmass = if elev_deg > 0.5 {
            1.0 / (sin_alt + 0.50572 * (elev_deg + 6.07995).powf(-1.6364))
        } else {
            32.0
        };
        // Beer-Lambert Rayleigh + ozone transmittance per RGB channel.
        let trans_r = (-0.065 * airmass).exp().clamp(0.08, 1.0);
        let trans_g = (-0.125 * airmass).exp().clamp(0.04, 1.0);
        let trans_b = (-0.240 * airmass).exp().clamp(0.02, 1.0);
        let peak = trans_r.max(1.0e-4);
        let sun_color = [
            (trans_r / peak).clamp(0.0, 1.0),
            (trans_g / peak).clamp(0.0, 1.0),
            (trans_b / peak).clamp(0.0, 1.0),
        ];

        let sun_intensity = (day_factor * (0.25 + 0.75 * sin_alt.max(0.0).sqrt()) * 4.5 * cloud_atten)
            .max(0.0);
        let night_factor = ((-elev_deg + 2.0) / 12.0).clamp(0.0, 1.0);
        let moon_intensity = night_factor * 0.28 * (1.0 - cloud_coverage.clamp(0.0, 1.0) * 0.55);

        let twilight = (1.0 - (elev_deg.abs() / 12.0).min(1.0)).max(0.0);
        let sky_zenith = [
            0.015 + day_factor * 0.14 + twilight * 0.08,
            0.025 + day_factor * 0.34 + twilight * 0.06,
            0.055 + day_factor * 0.74 + twilight * 0.10,
        ];
        let sky_horizon = [
            0.03 + day_factor * 0.55 + twilight * 0.42,
            0.04 + day_factor * 0.68 + twilight * 0.20,
            0.07 + day_factor * 0.86 + twilight * 0.08,
        ];
        let ibl_intensity = (0.14 + day_factor * 0.92) * (1.0 - cloud_coverage.clamp(0.0, 1.0) * 0.35);

        SolarState {
            sun_direction: sun_dir.to_array(),
            sun_color,
            sun_intensity,
            moon_direction: moon_dir.to_array(),
            moon_intensity,
            sky_zenith,
            sky_horizon,
            ibl_intensity,
            elevation_deg: elev_deg,
        }
    }
}

/// 3D turbulent wind field driving foliage, cloth, strand hair, clouds, and precipitation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindField3D {
    /// Horizontal normalized direction `[x, z]`.
    pub direction_xz: [f32; 2],
    /// Mean wind speed in m/s.
    pub speed: f32,
    /// Peak gust amplitude in m/s.
    pub gust_strength: f32,
    /// Spatial turbulence frequency (cycles / meter).
    pub turbulence_freq: f32,
}

impl Default for WindField3D {
    fn default() -> Self {
        Self {
            direction_xz: [0.8, 0.6],
            speed: 3.0,
            gust_strength: 1.5,
            turbulence_freq: 0.15,
        }
    }
}

impl WindField3D {
    /// Sample instantaneous 3D wind velocity (m/s) at world position `pos` and simulation time `time_s`.
    pub fn sample(&self, pos: Vec3, time_s: f32) -> Vec3 {
        let dir2 = glam::Vec2::from_array(self.direction_xz);
        let dir2 = if dir2.length_squared() > 1.0e-6 {
            dir2.normalize()
        } else {
            glam::Vec2::X
        };
        let base = Vec3::new(dir2.x, 0.0, dir2.y) * self.speed.max(0.0);
        let f = self.turbulence_freq.max(0.01);
        let p = pos * f;
        // Rolling gust front advected along wind direction.
        let gust_phase = p.x * dir2.x + p.z * dir2.y - time_s * (0.45 + self.speed * 0.06);
        let gust_env = (0.5 + 0.5 * (gust_phase * 0.7).sin()) * (0.5 + 0.5 * (gust_phase * 1.9 + 1.1).cos());
        let gust = Vec3::new(dir2.x, 0.0, dir2.y) * (self.gust_strength.max(0.0) * gust_env);
        // Divergence-free curl-like 3D eddy perturbation.
        let ex = (p.y * 2.1 + time_s * 1.7).sin() * (p.z * 1.6 - time_s * 1.1).cos();
        let ey = (p.z * 1.9 + time_s * 1.3).sin() * (p.x * 1.4 + time_s * 0.9).cos() * 0.35;
        let ez = (p.x * 2.3 - time_s * 1.5).sin() * (p.y * 1.7 + time_s * 1.2).cos();
        let eddy = Vec3::new(ex, ey, ez) * (0.25 * self.gust_strength.max(0.0) + 0.1 * self.speed.max(0.0));
        base + gust + eddy
    }
}

/// Lightning flash & delayed acoustic thunder cue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningEvent {
    /// World-space strike bolt origin (sky->ground center).
    pub strike_position: [f32; 3],
    /// Distance from listener in meters.
    pub distance_m: f32,
    /// Instantaneous flash intensity `[0.0, 12.0]` for sky/directional boost.
    pub flash_intensity: f32,
    /// Remaining seconds until thunder sound wave arrives (`distance_m / 343.0`).
    pub thunder_delay_s: f32,
    /// True on the exact tick thunder arrives at the listener.
    pub thunder_triggered: bool,
}

/// Complete real-time weather simulation controller.
#[derive(Clone, Debug)]
pub struct WeatherSystem {
    pub current: WeatherProfile,
    pub target: WeatherProfile,
    pub transition_rate: f32,
    pub time_of_day: TimeOfDay,
    pub wind: WindField3D,
    pub time_s: f32,
    /// Accumulated surface rain wetness `[0.0, 1.0]` (drives dark porous albedo + wet clearcoat).
    pub surface_wetness: f32,
    /// Standing puddle depth `[0.0, 1.0]`.
    pub puddle_level: f32,
    /// Accumulated upward-surface snow coverage `[0.0, 1.0]`.
    pub snow_coverage: f32,
    pub active_lightning: Option<LightningEvent>,
    rng_state: u64,
}

impl Default for WeatherSystem {
    fn default() -> Self {
        let clear = WeatherPreset::Clear.target_profile();
        Self {
            current: clear,
            target: clear,
            transition_rate: 0.25,
            time_of_day: TimeOfDay::default(),
            wind: WindField3D::default(),
            time_s: 0.0,
            surface_wetness: 0.0,
            puddle_level: 0.0,
            snow_coverage: 0.0,
            active_lightning: None,
            rng_state: 0x5EED_CAFE_1234_5678,
        }
    }
}

impl WeatherSystem {
    pub fn from_preset(preset: WeatherPreset) -> Self {
        let profile = preset.target_profile();
        let mut sys = Self {
            current: profile,
            target: profile,
            ..Self::default()
        };
        sys.wind.speed = profile.wind_speed;
        sys.wind.gust_strength = profile.gust_strength;
        if profile.rain_intensity > 0.2 {
            sys.surface_wetness = (profile.rain_intensity * 0.85).clamp(0.0, 1.0);
            sys.puddle_level = (profile.rain_intensity * 0.5).clamp(0.0, 1.0);
        }
        if profile.snow_intensity > 0.2 {
            sys.snow_coverage = (profile.snow_intensity * 0.7).clamp(0.0, 1.0);
        }
        sys
    }

    pub fn set_target_preset(&mut self, preset: WeatherPreset, transition_seconds: f32) {
        self.target = preset.target_profile();
        self.transition_rate = if transition_seconds <= 1.0e-4 {
            1.0e6
        } else {
            1.0 / transition_seconds
        };
    }

    fn next_rand01(&mut self) -> f32 {
        // SplitMix64 deterministic PRNG.
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as f32) / 16_777_216.0
    }

    /// Advance weather physics by `dt` seconds given the camera/listener world position.
    pub fn step(&mut self, dt: f32, listener_pos: Vec3) -> SolarState {
        let dt = if dt.is_finite() && dt > 0.0 {
            dt.min(0.5)
        } else {
            0.0
        };
        self.time_s += dt;
        self.time_of_day.advance(dt);

        // Smooth exponential transition toward target weather profile.
        let alpha = 1.0 - (-self.transition_rate * dt).exp();
        self.current = self.current.lerp(self.target, alpha);
        self.wind.speed = self.current.wind_speed;
        self.wind.gust_strength = self.current.gust_strength;

        // Wetness & puddle accumulation / evaporation driven by rain, temperature, and humidity.
        let rain = self.current.rain_intensity.clamp(0.0, 1.0);
        if rain > 0.01 {
            self.surface_wetness = (self.surface_wetness + rain * 0.09 * dt).clamp(0.0, 1.0);
            if self.surface_wetness > 0.45 {
                self.puddle_level = (self.puddle_level + rain * 0.035 * dt).clamp(0.0, 1.0);
            }
        } else {
            let dry_rate = ((self.current.temperature_c + 10.0).max(2.0) / 30.0)
                * (1.0 - self.current.humidity * 0.7)
                * 0.025;
            self.puddle_level = (self.puddle_level - dry_rate * 0.6 * dt).clamp(0.0, 1.0);
            self.surface_wetness = (self.surface_wetness - dry_rate * dt).clamp(0.0, 1.0);
        }

        // Snow accumulation / melt driven by snowfall and temperature.
        let snow = self.current.snow_intensity.clamp(0.0, 1.0);
        if snow > 0.01 && self.current.temperature_c <= 1.0 {
            self.snow_coverage = (self.snow_coverage + snow * 0.04 * dt).clamp(0.0, 1.0);
        } else if self.current.temperature_c > 1.0 {
            let melt = (self.current.temperature_c - 1.0) * 0.008 * dt;
            self.snow_coverage = (self.snow_coverage - melt).clamp(0.0, 1.0);
            if melt > 0.0 && self.snow_coverage > 0.01 {
                self.surface_wetness = (self.surface_wetness + melt * 0.5).clamp(0.0, 1.0);
            }
        }

        // Lightning strike & speed-of-sound thunder propagation (c = 343 m/s).
        if let Some(mut bolt) = self.active_lightning {
            bolt.flash_intensity = (bolt.flash_intensity * (-14.0 * dt).exp()).max(0.0);
            if bolt.flash_intensity < 0.02 {
                bolt.flash_intensity = 0.0;
            }
            let prev_delay = bolt.thunder_delay_s;
            bolt.thunder_delay_s = (bolt.thunder_delay_s - dt).max(0.0);
            bolt.thunder_triggered = prev_delay > 0.0 && bolt.thunder_delay_s <= 0.0;
            if bolt.flash_intensity == 0.0 && bolt.thunder_delay_s <= 0.0 && !bolt.thunder_triggered {
                self.active_lightning = None;
            } else {
                self.active_lightning = Some(bolt);
            }
        } else if self.current.lightning_rate_hz > 1.0e-4 && dt > 0.0 {
            let p_strike = 1.0 - (-self.current.lightning_rate_hz * dt).exp();
            if self.next_rand01() < p_strike {
                let angle = self.next_rand01() * TAU;
                let dist = 120.0 + self.next_rand01() * 1400.0;
                let strike_pos = [
                    listener_pos.x + angle.cos() * dist,
                    listener_pos.y + 420.0,
                    listener_pos.z + angle.sin() * dist,
                ];
                self.active_lightning = Some(LightningEvent {
                    strike_position: strike_pos,
                    distance_m: dist,
                    flash_intensity: 8.5 + self.next_rand01() * 3.5,
                    thunder_delay_s: dist / 343.0,
                    thunder_triggered: false,
                });
            }
        }

        let mut solar = self.time_of_day.evaluate(self.current.cloud_coverage);
        if let Some(bolt) = self.active_lightning {
            if bolt.flash_intensity > 0.05 {
                let f = bolt.flash_intensity * 0.35;
                solar.sky_zenith = [
                    (solar.sky_zenith[0] + f * 0.72).min(4.0),
                    (solar.sky_zenith[1] + f * 0.84).min(4.0),
                    (solar.sky_zenith[2] + f * 1.10).min(4.0),
                ];
                solar.ibl_intensity += f * 0.65;
            }
        }
        solar
    }

    /// Generate physically advected raindrop / snowflake streak particles around the camera.
    /// Returns `(position, color_rgba, size)` tuples ready for GPU particle instancing.
    pub fn generate_precipitation_particles(
        &self,
        camera_pos: Vec3,
        max_count: usize,
    ) -> Vec<([f32; 3], [f32; 4], f32)> {
        let rain = self.current.rain_intensity.clamp(0.0, 1.0);
        let snow = self.current.snow_intensity.clamp(0.0, 1.0);
        let intensity = rain.max(snow);
        if intensity < 0.02 || max_count == 0 {
            return Vec::new();
        }
        let is_snow = snow > rain;
        let count = ((max_count as f32) * intensity).round() as usize;
        let mut out = Vec::with_capacity(count);
        let box_half = 18.0_f32;
        let box_height = 16.0_f32;
        let wind_v = self.wind.sample(camera_pos, self.time_s);
        let fall_speed = if is_snow { 1.8 } else { 14.5 };

        for i in 0..count {
            let fi = i as f32 + 1.0;
            // Halton/R3 low-discrepancy spatial seeding wrapped around camera box.
            let rx = (fi * 0.754_877_7).fract();
            let ry = (fi * 0.569_840_3).fract();
            let rz = (fi * 0.430_159_7).fract();
            let swirl = if is_snow {
                ((self.time_s * 1.8 + fi * 0.37).sin()) * 0.45
            } else {
                0.0
            };
            let wx = (rx * 2.0 * box_half + wind_v.x * self.time_s * 0.35 + swirl).rem_euclid(2.0 * box_half) - box_half;
            let wy = (ry * box_height - fall_speed * self.time_s).rem_euclid(box_height) - 2.0;
            let wz = (rz * 2.0 * box_half + wind_v.z * self.time_s * 0.35).rem_euclid(2.0 * box_half) - box_half;
            let pos = [camera_pos.x + wx, camera_pos.y + wy, camera_pos.z + wz];
            let (color, size) = if is_snow {
                ([0.92, 0.96, 1.0, 0.80], 0.045 + (fi * 0.31).fract() * 0.03)
            } else {
                ([0.75, 0.84, 0.96, 0.52], 0.025 + (fi * 0.19).fract() * 0.02)
            };
            out.push((pos, color, size));
        }
        out
    }

    /// Pack weather GPU uniform `[time_s, surface_wetness, snow_coverage, wind_strength_norm]`.
    pub fn gpu_uniforms(&self) -> [f32; 4] {
        [
            self.time_s,
            self.surface_wetness.clamp(0.0, 1.0),
            self.snow_coverage.clamp(0.0, 1.0),
            (self.wind.speed / 25.0).clamp(0.0, 2.0),
        ]
    }
}

/// Helper converting Kelvin color temperature (1500K–15000K) to linear RGB approximation.
pub fn kelvin_to_rgb(kelvin: f32) -> [f32; 3] {
    let t = kelvin.clamp(1500.0, 15000.0) / 100.0;
    let r = if t <= 66.0 {
        1.0
    } else {
        (329.698_73 * (t - 60.0).powf(-0.133_204_76) / 255.0).clamp(0.0, 1.0)
    };
    let g = if t <= 66.0 {
        ((99.470_8 * t.ln() - 161.119_57) / 255.0).clamp(0.0, 1.0)
    } else {
        (288.122_16 * (t - 60.0).powf(-0.075_514_85) / 255.0).clamp(0.0, 1.0)
    };
    let b = if t >= 66.0 {
        1.0
    } else if t <= 19.0 {
        0.0
    } else {
        ((138.517_73 * (t - 10.0).ln() - 305.044_8) / 255.0).clamp(0.0, 1.0)
    };
    // Approximate sRGB -> linear.
    [r.powf(2.2), g.powf(2.2), b.powf(2.2)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_arc_noon_highest_midnight_below_horizon_sunset_warmer() {
        let noon = TimeOfDay { hour: 12.0, ..TimeOfDay::default() }.evaluate(0.0);
        let sunset = TimeOfDay { hour: 19.2, ..TimeOfDay::default() }.evaluate(0.0);
        let midnight = TimeOfDay { hour: 0.0, ..TimeOfDay::default() }.evaluate(0.0);

        assert!(noon.elevation_deg > 50.0, "noon sun should be high: {}", noon.elevation_deg);
        assert!(noon.sun_intensity > 3.0);
        assert!(midnight.elevation_deg < -10.0, "midnight sun below horizon: {}", midnight.elevation_deg);
        assert_eq!(midnight.sun_intensity, 0.0);
        assert!(midnight.moon_intensity > 0.1);
        // Sunset red/blue ratio should be noticeably warmer than noon.
        let noon_rb = noon.sun_color[0] / noon.sun_color[2].max(1e-4);
        let sunset_rb = sunset.sun_color[0] / sunset.sun_color[2].max(1e-4);
        assert!(sunset_rb > noon_rb * 1.25, "sunset should redden: {sunset_rb} vs {noon_rb}");
    }

    #[test]
    fn thunderstorm_accumulates_wetness_triggers_lightning_and_delayed_thunder() {
        let mut ws = WeatherSystem::from_preset(WeatherPreset::Clear);
        ws.set_target_preset(WeatherPreset::Thunderstorm, 1.0);
        let mut saw_lightning = false;
        let mut saw_thunder = false;
        for _ in 0..400 {
            ws.step(0.05, Vec3::ZERO);
            if let Some(bolt) = ws.active_lightning {
                if bolt.flash_intensity > 1.0 {
                    saw_lightning = true;
                    assert!(bolt.distance_m >= 120.0);
                }
                if bolt.thunder_triggered {
                    saw_thunder = true;
                }
            }
        }
        assert!(ws.surface_wetness > 0.75, "rain must soak surfaces: {}", ws.surface_wetness);
        assert!(ws.puddle_level > 0.15, "heavy rain must form puddles: {}", ws.puddle_level);
        assert!(saw_lightning, "thunderstorm should trigger lightning within 20s");
        assert!(saw_thunder, "lightning must produce speed-of-sound delayed thunder");

        // Precipitation particles should be generated around camera.
        let drops = ws.generate_precipitation_particles(Vec3::new(0.0, 2.0, 0.0), 512);
        assert!(drops.len() > 400);
    }

    #[test]
    fn blizzard_accumulates_snow_and_wind_field_is_bounded_and_varies() {
        let mut ws = WeatherSystem::from_preset(WeatherPreset::Blizzard);
        ws.snow_coverage = 0.0;
        for _ in 0..100 {
            ws.step(0.1, Vec3::ZERO);
        }
        assert!(ws.snow_coverage > 0.35);
        let w0 = ws.wind.sample(Vec3::ZERO, 0.0);
        let w1 = ws.wind.sample(Vec3::new(10.0, 2.0, -5.0), 1.5);
        assert!(w0.length() > 10.0);
        assert!((w0 - w1).length() > 0.5, "wind field should vary spatially and temporally");
    }

    #[test]
    fn clear_evaporates_wetness_and_melts_snow_when_warm() {
        let mut ws = WeatherSystem::from_preset(WeatherPreset::Clear);
        ws.surface_wetness = 0.9;
        ws.snow_coverage = 0.5;
        for _ in 0..200 {
            ws.step(0.25, Vec3::ZERO);
        }
        assert!(ws.surface_wetness < 0.4, "wetness should evaporate: {}", ws.surface_wetness);
        assert!(ws.snow_coverage < 0.05, "snow should melt at 22C: {}", ws.snow_coverage);
    }
}
