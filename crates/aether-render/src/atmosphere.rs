//! Bruneton / Hillaire Precomputed Physical Sky, Aerial Perspective, 3D Cloud Noise LUTs,
//! 2D Cloud Shadow Map, and Dynamic Weather Shader State.

use crate::pso::PsoDeviceExt;
use crate::post::VolumetricCloudsConfig;
use bytemuck::{bytes_of, Pod, Zeroable};

pub const TRANSMITTANCE_WIDTH: u32 = 256;
pub const TRANSMITTANCE_HEIGHT: u32 = 64;
pub const MULTI_SCATTER_SIZE: u32 = 32;
pub const SKY_VIEW_WIDTH: u32 = 192;
pub const SKY_VIEW_HEIGHT: u32 = 108;
pub const AERIAL_LUT_SIZE: u32 = 32;
pub const CLOUD_SHAPE_SIZE: u32 = 64;
pub const CLOUD_DETAIL_SIZE: u32 = 32;
pub const CLOUD_SHADOW_SIZE: u32 = 128;

/// Physical Bruneton / Hillaire atmospheric scattering configuration + fog/bloom/godray controls.
///
/// Defaults to `enabled: false` so existing scenes and `ClearColor` tests preserve their exact
/// behavior unless physical sky is explicitly enabled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereConfig {
    pub enabled: bool,
    pub planet_radius_km: f32,
    pub atmosphere_top_radius_km: f32,
    pub rayleigh_scattering_km: [f32; 3],
    pub rayleigh_scale_height_km: f32,
    pub mie_scattering_km: f32,
    pub mie_absorption_km: f32,
    pub mie_scale_height_km: f32,
    pub mie_anisotropy_g: f32,
    pub ozone_absorption_km: [f32; 3],
    pub ozone_center_km: f32,
    pub ozone_half_width_km: f32,
    pub ground_albedo: [f32; 3],
    pub sun_angular_radius_rad: f32,
    pub aerial_perspective_km: f32,
    pub aerial_perspective_strength: f32,
    pub sky_exposure: f32,
    pub night_star_intensity: f32,
    pub cloud_shadow_strength: f32,
    pub fog_density: f32,
    pub fog_height_falloff: f32,
    pub fog_color: [f32; 3],
    pub bloom_intensity: f32,
    pub godray_strength: f32,
}

impl Default for AtmosphereConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            planet_radius_km: 6360.0,
            atmosphere_top_radius_km: 6460.0,
            rayleigh_scattering_km: [5.802e-3, 13.558e-3, 33.100e-3],
            rayleigh_scale_height_km: 8.0,
            mie_scattering_km: 3.996e-3,
            mie_absorption_km: 4.40e-3,
            mie_scale_height_km: 1.2,
            mie_anisotropy_g: 0.80,
            ozone_absorption_km: [0.650e-3, 1.881e-3, 0.085e-3],
            ozone_center_km: 25.0,
            ozone_half_width_km: 15.0,
            ground_albedo: [0.3, 0.3, 0.3],
            sun_angular_radius_rad: 0.004675,
            aerial_perspective_km: 32.0,
            aerial_perspective_strength: 1.0,
            sky_exposure: 1.0,
            night_star_intensity: 1.0,
            cloud_shadow_strength: 0.85,
            fog_density: 0.0,
            fog_height_falloff: 0.15,
            fog_color: [0.68, 0.76, 0.86],
            bloom_intensity: 0.0,
            godray_strength: 0.0,
        }
    }
}

impl AtmosphereConfig {
    pub fn sanitized(self) -> Self {
        let clamp_pos = |v: f32, fallback: f32, min_v: f32, max_v: f32| {
            if v.is_finite() {
                v.clamp(min_v, max_v)
            } else {
                fallback
            }
        };
        let planet_r = clamp_pos(self.planet_radius_km, 6360.0, 100.0, 100_000.0);
        let top_r = clamp_pos(
            self.atmosphere_top_radius_km,
            planet_r + 100.0,
            planet_r + 1.0,
            planet_r + 5_000.0,
        );
        Self {
            enabled: self.enabled,
            planet_radius_km: planet_r,
            atmosphere_top_radius_km: top_r,
            rayleigh_scattering_km: self
                .rayleigh_scattering_km
                .map(|v| clamp_pos(v, 0.01, 0.0, 1.0)),
            rayleigh_scale_height_km: clamp_pos(self.rayleigh_scale_height_km, 8.0, 0.1, 200.0),
            mie_scattering_km: clamp_pos(self.mie_scattering_km, 3.996e-3, 0.0, 1.0),
            mie_absorption_km: clamp_pos(self.mie_absorption_km, 4.40e-3, 0.0, 1.0),
            mie_scale_height_km: clamp_pos(self.mie_scale_height_km, 1.2, 0.05, 100.0),
            mie_anisotropy_g: clamp_pos(self.mie_anisotropy_g, 0.80, -0.95, 0.99),
            ozone_absorption_km: self
                .ozone_absorption_km
                .map(|v| clamp_pos(v, 0.001, 0.0, 1.0)),
            ozone_center_km: clamp_pos(self.ozone_center_km, 25.0, 1.0, 200.0),
            ozone_half_width_km: clamp_pos(self.ozone_half_width_km, 15.0, 0.5, 100.0),
            ground_albedo: self.ground_albedo.map(|v| clamp_pos(v, 0.3, 0.0, 1.0)),
            sun_angular_radius_rad: clamp_pos(self.sun_angular_radius_rad, 0.004675, 0.0005, 0.25),
            aerial_perspective_km: clamp_pos(self.aerial_perspective_km, 32.0, 0.05, 500.0),
            aerial_perspective_strength: clamp_pos(
                self.aerial_perspective_strength,
                1.0,
                0.0,
                8.0,
            ),
            sky_exposure: clamp_pos(self.sky_exposure, 1.0, 0.01, 32.0),
            night_star_intensity: clamp_pos(self.night_star_intensity, 1.0, 0.0, 8.0),
            cloud_shadow_strength: clamp_pos(self.cloud_shadow_strength, 0.85, 0.0, 1.0),
            fog_density: clamp_pos(self.fog_density, 0.0, 0.0, 10.0),
            fog_height_falloff: clamp_pos(self.fog_height_falloff, 0.15, 0.01, 4.0),
            fog_color: self.fog_color.map(|v| clamp_pos(v, 0.5, 0.0, 2.0)),
            bloom_intensity: clamp_pos(self.bloom_intensity, 0.0, 0.0, 2.0),
            godray_strength: clamp_pos(self.godray_strength, 0.0, 0.0, 4.0),
        }
    }

    pub fn medium_params_equal(&self, other: &Self) -> bool {
        self.planet_radius_km.to_bits() == other.planet_radius_km.to_bits()
            && self.atmosphere_top_radius_km.to_bits() == other.atmosphere_top_radius_km.to_bits()
            && self.rayleigh_scattering_km.map(f32::to_bits)
                == other.rayleigh_scattering_km.map(f32::to_bits)
            && self.rayleigh_scale_height_km.to_bits() == other.rayleigh_scale_height_km.to_bits()
            && self.mie_scattering_km.to_bits() == other.mie_scattering_km.to_bits()
            && self.mie_absorption_km.to_bits() == other.mie_absorption_km.to_bits()
            && self.mie_scale_height_km.to_bits() == other.mie_scale_height_km.to_bits()
            && self.mie_anisotropy_g.to_bits() == other.mie_anisotropy_g.to_bits()
            && self.ozone_absorption_km.map(f32::to_bits)
                == other.ozone_absorption_km.map(f32::to_bits)
            && self.ozone_center_km.to_bits() == other.ozone_center_km.to_bits()
            && self.ozone_half_width_km.to_bits() == other.ozone_half_width_km.to_bits()
            && self.ground_albedo.map(f32::to_bits) == other.ground_albedo.map(f32::to_bits)
    }

    /// Evaluate approximate zenith sky & ground bounce radiance for dynamic PBR / water IBL fallback.
    pub fn sample_sky_ground_ibl(
        &self,
        sun_dir: [f32; 3],
        sun_color: [f32; 3],
        sun_intensity: f32,
    ) -> ([f32; 3], [f32; 3]) {
        let cfg = self.sanitized();
        let sy = sun_dir[1].clamp(-1.0, 1.0);
        let mu = sy.max(-0.08);
        let chapman = 1.0 / (mu.max(0.03) + 0.15 * (93.885 - mu.max(0.0).acos().to_degrees()).max(1.0).powf(-1.253));
        let optical_path = chapman.min(35.0) * cfg.rayleigh_scale_height_km;
        let t_sun = [
            (-(cfg.rayleigh_scattering_km[0] * optical_path
                + (cfg.mie_scattering_km + cfg.mie_absorption_km) * (chapman.min(35.0) * cfg.mie_scale_height_km)
                + cfg.ozone_absorption_km[0] * 12.0))
                .exp(),
            (-(cfg.rayleigh_scattering_km[1] * optical_path
                + (cfg.mie_scattering_km + cfg.mie_absorption_km) * (chapman.min(35.0) * cfg.mie_scale_height_km)
                + cfg.ozone_absorption_km[1] * 12.0))
                .exp(),
            (-(cfg.rayleigh_scattering_km[2] * optical_path
                + (cfg.mie_scattering_km + cfg.mie_absorption_km) * (chapman.min(35.0) * cfg.mie_scale_height_km)
                + cfg.ozone_absorption_km[2] * 12.0))
                .exp(),
        ];
        let twilight = ((sy + 0.12) / 0.25).clamp(0.0, 1.0);
        let solar = [
            sun_color[0].max(0.0) * sun_intensity.max(0.0) * twilight * cfg.sky_exposure,
            sun_color[1].max(0.0) * sun_intensity.max(0.0) * twilight * cfg.sky_exposure,
            sun_color[2].max(0.0) * sun_intensity.max(0.0) * twilight * cfg.sky_exposure,
        ];
        let night_airglow = [
            0.012 * cfg.night_star_intensity,
            0.018 * cfg.night_star_intensity,
            0.042 * cfg.night_star_intensity,
        ];
        let ray_base = [
            cfg.rayleigh_scattering_km[0] * cfg.rayleigh_scale_height_km * 3.8,
            cfg.rayleigh_scattering_km[1] * cfg.rayleigh_scale_height_km * 3.8,
            cfg.rayleigh_scattering_km[2] * cfg.rayleigh_scale_height_km * 3.8,
        ];
        let sky = [
            (ray_base[0] * solar[0] * (0.4 + 0.6 * t_sun[0]) + night_airglow[0]).min(4.0),
            (ray_base[1] * solar[1] * (0.4 + 0.6 * t_sun[1]) + night_airglow[1]).min(4.0),
            (ray_base[2] * solar[2] * (0.4 + 0.6 * t_sun[2]) + night_airglow[2]).min(4.0),
        ];
        let ndl = sy.max(0.0);
        let ground = [
            ((t_sun[0] * solar[0] * ndl * 0.22 + sky[0] * 0.35) * cfg.ground_albedo[0]).min(2.0),
            ((t_sun[1] * solar[1] * ndl * 0.22 + sky[1] * 0.35) * cfg.ground_albedo[1]).min(2.0),
            ((t_sun[2] * solar[2] * ndl * 0.22 + sky[2] * 0.35) * cfg.ground_albedo[2]).min(2.0),
        ];
        (sky, ground)
    }
}

/// Extended dynamic weather state controlling rain wetness, puddle ripples, snow, and foliage wind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherShaderState {
    pub time_sec: f32,
    pub rain_intensity: f32,
    pub wetness: f32,
    pub puddle_coverage: f32,
    pub snow_accumulation: f32,
    pub snow_height_min: f32,
    pub wind_strength: f32,
    pub wind_direction: [f32; 2],
    pub gust_strength: f32,
    pub ripple_scale: f32,
}

impl Default for WeatherShaderState {
    fn default() -> Self {
        Self {
            time_sec: 0.0,
            rain_intensity: 0.0,
            wetness: 0.0,
            puddle_coverage: 0.0,
            snow_accumulation: 0.0,
            snow_height_min: -1.0e5,
            wind_strength: 0.0,
            wind_direction: [1.0, 0.0],
            gust_strength: 0.0,
            ripple_scale: 1.0,
        }
    }
}

impl WeatherShaderState {
    pub fn sanitized(self) -> Self {
        let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
        let dx = fin(self.wind_direction[0], 1.0);
        let dz = fin(self.wind_direction[1], 0.0);
        let len = (dx * dx + dz * dz).sqrt();
        let wdir = if len > 1e-5 {
            [dx / len, dz / len]
        } else {
            [1.0, 0.0]
        };
        Self {
            time_sec: fin(self.time_sec, 0.0),
            rain_intensity: fin(self.rain_intensity, 0.0).clamp(0.0, 1.0),
            wetness: fin(self.wetness, 0.0).clamp(0.0, 1.0),
            puddle_coverage: fin(self.puddle_coverage, 0.0).clamp(0.0, 1.0),
            snow_accumulation: fin(self.snow_accumulation, 0.0).clamp(0.0, 1.0),
            snow_height_min: fin(self.snow_height_min, -1.0e5),
            wind_strength: fin(self.wind_strength, 0.0).clamp(0.0, 4.0),
            wind_direction: wdir,
            gust_strength: fin(self.gust_strength, 0.0).clamp(0.0, 4.0),
            ripple_scale: fin(self.ripple_scale, 1.0).clamp(0.1, 8.0),
        }
    }

    pub fn from_legacy_params(time_s: f32, wetness: f32, snow_coverage: f32, wind_strength: f32) -> Self {
        let w = if wetness.is_finite() { wetness.clamp(0.0, 1.0) } else { 0.0 };
        let puddle = ((w - 0.12).max(0.0) / 0.88).clamp(0.0, 1.0);
        Self {
            time_sec: if time_s.is_finite() { time_s } else { 0.0 },
            rain_intensity: w,
            wetness: w,
            puddle_coverage: puddle,
            snow_accumulation: if snow_coverage.is_finite() { snow_coverage.clamp(0.0, 1.0) } else { 0.0 },
            snow_height_min: -1.0e5,
            wind_strength: if wind_strength.is_finite() { wind_strength.clamp(0.0, 4.0) } else { 0.0 },
            wind_direction: [1.0, 0.0],
            gust_strength: 0.0,
            ripple_scale: 1.0,
        }
    }
}

/// Cumulative compute dispatch & caching telemetry for Bruneton LUTs & volumetric cloud maps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtmosphereStats {
    pub transmittance_dispatches: u64,
    pub multi_scatter_dispatches: u64,
    pub sky_view_dispatches: u64,
    pub aerial_perspective_dispatches: u64,
    pub cloud_noise_dispatches: u64,
    pub cloud_shadow_dispatches: u64,
    pub static_luts_dirty: bool,
    pub dynamic_luts_dirty: bool,
    pub tracked_vram_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct AtmosphereUniforms {
    pub inv_view_proj: [[f32; 4]; 4],
    pub camera_pos_exposure: [f32; 4],
    pub sun_dir_intensity: [f32; 4],
    pub sun_color_radius: [f32; 4],
    pub radii_rayleigh_h: [f32; 4],
    pub rayleigh_scat_mie_g: [f32; 4],
    pub mie_ext_ozone: [f32; 4],
    pub ozone_abs_aerial_km: [f32; 4],
    pub ground_albedo_aerial_str: [f32; 4],
    pub flags_and_fx: [f32; 4],
    pub cloud_shadow_bounds: [f32; 4],
    pub cloud_params_extra: [f32; 4],
    pub cloud_wind_extra: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DynamicLutKey {
    sun_dir: [u32; 3],
    sun_color: [u32; 3],
    sun_intensity: u32,
    camera_y: u32,
    inv_view_proj: [[u32; 4]; 4],
    aerial_perspective_km: u32,
    sky_exposure: u32,
    night_star_intensity: u32,
}

impl DynamicLutKey {
    fn from_params(
        cfg: &AtmosphereConfig,
        camera_pos: [f32; 3],
        sun_dir: [f32; 3],
        sun_color: [f32; 3],
        sun_intensity: f32,
        inv_vp: glam::Mat4,
    ) -> Self {
        let cols = inv_vp.to_cols_array_2d();
        Self {
            sun_dir: sun_dir.map(f32::to_bits),
            sun_color: sun_color.map(f32::to_bits),
            sun_intensity: sun_intensity.to_bits(),
            camera_y: camera_pos[1].to_bits(),
            inv_view_proj: cols.map(|c| c.map(f32::to_bits)),
            aerial_perspective_km: cfg.aerial_perspective_km.to_bits(),
            sky_exposure: cfg.sky_exposure.to_bits(),
            night_star_intensity: cfg.night_star_intensity.to_bits(),
        }
    }
}

/// Pure CPU dirty-flag tracker used by both `AtmosphereGpu` and unit tests.
#[derive(Clone, Debug, Default)]
pub(crate) struct AtmosphereCacheState {
    last_medium: Option<AtmosphereConfig>,
    last_dynamic: Option<DynamicLutKey>,
    pub static_dirty: bool,
    pub dynamic_dirty: bool,
}

impl AtmosphereCacheState {
    pub fn evaluate(
        &mut self,
        cfg: &AtmosphereConfig,
        camera_pos: [f32; 3],
        sun_dir: [f32; 3],
        sun_color: [f32; 3],
        sun_intensity: f32,
        inv_vp: glam::Mat4,
    ) -> (bool, bool) {
        if !cfg.enabled {
            return (false, false);
        }
        let static_dirty = match &self.last_medium {
            Some(prev) => !prev.medium_params_equal(cfg),
            None => true,
        };
        let dyn_key =
            DynamicLutKey::from_params(cfg, camera_pos, sun_dir, sun_color, sun_intensity, inv_vp);
        let dynamic_dirty = static_dirty
            || match &self.last_dynamic {
                Some(prev) => *prev != dyn_key,
                None => true,
            };
        self.static_dirty = static_dirty;
        self.dynamic_dirty = dynamic_dirty;
        (static_dirty, dynamic_dirty)
    }

    pub fn mark_dispatched(
        &mut self,
        cfg: &AtmosphereConfig,
        camera_pos: [f32; 3],
        sun_dir: [f32; 3],
        sun_color: [f32; 3],
        sun_intensity: f32,
        inv_vp: glam::Mat4,
    ) {
        self.last_medium = Some(*cfg);
        self.last_dynamic = Some(DynamicLutKey::from_params(
            cfg,
            camera_pos,
            sun_dir,
            sun_color,
            sun_intensity,
            inv_vp,
        ));
        self.static_dirty = false;
        self.dynamic_dirty = false;
    }
}

pub(crate) struct AtmosphereGpu {
    pub post_bgl: wgpu::BindGroupLayout,
    pub post_bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,

    _transmittance_tex: wgpu::Texture,
    _multi_scatter_tex: wgpu::Texture,
    _sky_view_tex: wgpu::Texture,
    _aerial_tex: wgpu::Texture,
    _cloud_shape_tex: wgpu::Texture,
    _cloud_detail_tex: wgpu::Texture,
    _cloud_shadow_tex: wgpu::Texture,

    transmittance_pipe: wgpu::ComputePipeline,
    transmittance_bg: wgpu::BindGroup,
    multi_scatter_pipe: wgpu::ComputePipeline,
    multi_scatter_bg: wgpu::BindGroup,
    sky_view_pipe: wgpu::ComputePipeline,
    sky_view_bg: wgpu::BindGroup,
    aerial_pipe: wgpu::ComputePipeline,
    aerial_bg: wgpu::BindGroup,

    cloud_shadow_pipe: wgpu::ComputePipeline,
    cloud_shadow_clear_pipe: wgpu::ComputePipeline,
    cloud_shadow_bg: wgpu::BindGroup,
    cloud_shadow_cleared: bool,

    sky_hdr_depth_bgl: wgpu::BindGroupLayout,
    sky_hdr_pipe: wgpu::RenderPipeline,

    cache: AtmosphereCacheState,
    stats: AtmosphereStats,
}

impl AtmosphereGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-atmos-uniforms"),
            size: std::mem::size_of::<AtmosphereUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let make_tex = |label, extent, dim, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: dim,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            })
        };

        let transmittance_tex = make_tex(
            "aether-bruneton-transmittance-lut",
            wgpu::Extent3d {
                width: TRANSMITTANCE_WIDTH,
                height: TRANSMITTANCE_HEIGHT,
                depth_or_array_layers: 1,
            },
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba16Float,
        );
        let multi_scatter_tex = make_tex(
            "aether-bruneton-multiscatter-lut",
            wgpu::Extent3d {
                width: MULTI_SCATTER_SIZE,
                height: MULTI_SCATTER_SIZE,
                depth_or_array_layers: 1,
            },
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba16Float,
        );
        let sky_view_tex = make_tex(
            "aether-bruneton-skyview-lut",
            wgpu::Extent3d {
                width: SKY_VIEW_WIDTH,
                height: SKY_VIEW_HEIGHT,
                depth_or_array_layers: 1,
            },
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba16Float,
        );
        let aerial_tex = make_tex(
            "aether-bruneton-aerial-lut",
            wgpu::Extent3d {
                width: AERIAL_LUT_SIZE,
                height: AERIAL_LUT_SIZE,
                depth_or_array_layers: AERIAL_LUT_SIZE,
            },
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba16Float,
        );
        let cloud_shape_tex = make_tex(
            "aether-cloud-shape-3d-lut",
            wgpu::Extent3d {
                width: CLOUD_SHAPE_SIZE,
                height: CLOUD_SHAPE_SIZE,
                depth_or_array_layers: CLOUD_SHAPE_SIZE,
            },
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let cloud_detail_tex = make_tex(
            "aether-cloud-detail-3d-lut",
            wgpu::Extent3d {
                width: CLOUD_DETAIL_SIZE,
                height: CLOUD_DETAIL_SIZE,
                depth_or_array_layers: CLOUD_DETAIL_SIZE,
            },
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let cloud_shadow_tex = make_tex(
            "aether-cloud-shadow-2d",
            wgpu::Extent3d {
                width: CLOUD_SHADOW_SIZE,
                height: CLOUD_SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba16Float,
        );

        let sample_view = |tex: &wgpu::Texture| {
            tex.create_view(&wgpu::TextureViewDescriptor {
                usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
                ..Default::default()
            })
        };
        let storage_view = |tex: &wgpu::Texture| {
            tex.create_view(&wgpu::TextureViewDescriptor {
                usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
                ..Default::default()
            })
        };

        let trans_sample = sample_view(&transmittance_tex);
        let trans_store = storage_view(&transmittance_tex);
        let ms_sample = sample_view(&multi_scatter_tex);
        let ms_store = storage_view(&multi_scatter_tex);
        let sky_sample = sample_view(&sky_view_tex);
        let sky_store = storage_view(&sky_view_tex);
        let aerial_sample = sample_view(&aerial_tex);
        let aerial_store = storage_view(&aerial_tex);
        let shape_sample = sample_view(&cloud_shape_tex);
        let shape_store = storage_view(&cloud_shape_tex);
        let detail_sample = sample_view(&cloud_detail_tex);
        let detail_store = storage_view(&cloud_detail_tex);
        let shadow_sample = sample_view(&cloud_shadow_tex);
        let shadow_store = storage_view(&cloud_shadow_tex);

        let atmos_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-atmos-clamp-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sky_view_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-skyview-wrap-samp"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cloud_noise_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-cloud-noise-repeat-samp"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-post-atmos-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-post-atmos-bg"),
            layout: &post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&trans_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sky_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&aerial_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&atmos_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&sky_view_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&shape_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&detail_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(&cloud_noise_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&shadow_sample),
                },
            ],
        });

        let make_compute = |label: &str, wgsl: &str, entry: &str| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            });
            device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: None,
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };

        let trans_src = format!("{ATMOS_COMMON_WGSL}\n{TRANSMITTANCE_CS_WGSL}");
        let transmittance_pipe = make_compute("aether-bruneton-trans", &trans_src, "cs_transmittance");
        let transmittance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-bruneton-trans-bg"),
            layout: &transmittance_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&trans_store),
                },
            ],
        });

        let ms_src = format!("{ATMOS_COMMON_WGSL}\n{MULTI_SCATTER_CS_WGSL}");
        let multi_scatter_pipe = make_compute("aether-bruneton-ms", &ms_src, "cs_multi_scatter");
        let multi_scatter_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-bruneton-ms-bg"),
            layout: &multi_scatter_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&trans_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&atmos_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&ms_store),
                },
            ],
        });

        let sky_src = format!("{ATMOS_COMMON_WGSL}\n{SKY_VIEW_CS_WGSL}");
        let sky_view_pipe = make_compute("aether-bruneton-skyview", &sky_src, "cs_sky_view");
        let sky_view_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-bruneton-skyview-bg"),
            layout: &sky_view_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&trans_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&ms_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&atmos_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&sky_store),
                },
            ],
        });

        let aerial_src = format!("{ATMOS_COMMON_WGSL}\n{AERIAL_CS_WGSL}");
        let aerial_pipe = make_compute("aether-bruneton-aerial", &aerial_src, "cs_aerial");
        let aerial_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-bruneton-aerial-bg"),
            layout: &aerial_pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&trans_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&ms_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&atmos_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&aerial_store),
                },
            ],
        });

        let cloud_shape_pipe = make_compute("aether-cloud-shape-cs", CLOUD_NOISE_CS_WGSL, "cs_cloud_shape");
        let cloud_detail_pipe = make_compute("aether-cloud-detail-cs", CLOUD_NOISE_CS_WGSL, "cs_cloud_detail");
        let cloud_shape_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-cloud-shape-bg"),
            layout: &cloud_shape_pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&shape_store),
            }],
        });
        let cloud_detail_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-cloud-detail-bg"),
            layout: &cloud_detail_pipe.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&detail_store),
            }],
        });

        let shadow_src = format!("{ATMOS_COMMON_WGSL}\n{CLOUD_SHADOW_CS_WGSL}");
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cloud-shadow-cs"),
            source: wgpu::ShaderSource::Wgsl(shadow_src.into()),
        });
        let cloud_shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cloud-shadow-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let cloud_shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cloud-shadow-pl"),
            bind_group_layouts: &[Some(&cloud_shadow_bgl)],
            immediate_size: 0,
        });
        let cloud_shadow_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-cloud-shadow-pipe"),
            layout: Some(&cloud_shadow_pl),
            module: &shadow_shader,
            entry_point: Some("cs_cloud_shadow"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cloud_shadow_clear_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-cloud-shadow-clear-pipe"),
            layout: Some(&cloud_shadow_pl),
            module: &shadow_shader,
            entry_point: Some("cs_cloud_shadow_clear"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cloud_shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-cloud-shadow-bg"),
            layout: &cloud_shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shape_sample),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&cloud_noise_samp),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&shadow_store),
                },
            ],
        });

        // Pre-bake tileable 3D cloud shape & detail LUTs once at startup + clear shadow map to 1.0.
        let mut init_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-atmos-startup-bake"),
        });
        {
            let mut pass = init_enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-cloud-noise-bake"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&cloud_shape_pipe);
            pass.set_bind_group(0, &cloud_shape_bg, &[]);
            let g_shape = CLOUD_SHAPE_SIZE / 4;
            pass.dispatch_workgroups(g_shape, g_shape, g_shape);

            pass.set_pipeline(&cloud_detail_pipe);
            pass.set_bind_group(0, &cloud_detail_bg, &[]);
            let g_detail = CLOUD_DETAIL_SIZE / 4;
            pass.dispatch_workgroups(g_detail, g_detail, g_detail);

            pass.set_pipeline(&cloud_shadow_clear_pipe);
            pass.set_bind_group(0, &cloud_shadow_bg, &[]);
            let g_shad = CLOUD_SHADOW_SIZE / 8;
            pass.dispatch_workgroups(g_shad, g_shad, 1);
        }
        queue.submit([init_enc.finish()]);

        let sky_hdr_depth_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-sky-hdr-depth-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let sky_hdr_src = format!("{ATMOS_COMMON_WGSL}\n{SKY_HDR_COMPOSITE_WGSL}");
        let sky_hdr_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-sky-hdr-shader"),
            source: wgpu::ShaderSource::Wgsl(sky_hdr_src.into()),
        });
        let sky_hdr_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-sky-hdr-pl"),
            bind_group_layouts: &[Some(&post_bgl), Some(&sky_hdr_depth_bgl)],
            immediate_size: 0,
        });
        let sky_hdr_pipe = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-sky-hdr-pipe"),
            layout: Some(&sky_hdr_pl),
            vertex: wgpu::VertexState {
                module: &sky_hdr_shader,
                entry_point: Some("vs_sky_hdr"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_hdr_shader,
                entry_point: Some("fs_sky_hdr"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::temporal::HDR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let tracked_vram_bytes = Self::compute_vram_bytes();
        let stats = AtmosphereStats {
            cloud_noise_dispatches: 2,
            tracked_vram_bytes,
            ..Default::default()
        };

        Self {
            post_bgl,
            post_bind_group,
            uniform_buf,
            _transmittance_tex: transmittance_tex,
            _multi_scatter_tex: multi_scatter_tex,
            _sky_view_tex: sky_view_tex,
            _aerial_tex: aerial_tex,
            _cloud_shape_tex: cloud_shape_tex,
            _cloud_detail_tex: cloud_detail_tex,
            _cloud_shadow_tex: cloud_shadow_tex,
            transmittance_pipe,
            transmittance_bg,
            multi_scatter_pipe,
            multi_scatter_bg,
            sky_view_pipe,
            sky_view_bg,
            aerial_pipe,
            aerial_bg,
            cloud_shadow_pipe,
            cloud_shadow_clear_pipe,
            cloud_shadow_bg,
            cloud_shadow_cleared: true,
            sky_hdr_depth_bgl,
            sky_hdr_pipe,
            cache: AtmosphereCacheState::default(),
            stats,
        }
    }

    pub const fn compute_vram_bytes() -> u64 {
        let trans = (TRANSMITTANCE_WIDTH as u64) * (TRANSMITTANCE_HEIGHT as u64) * 8;
        let ms = (MULTI_SCATTER_SIZE as u64) * (MULTI_SCATTER_SIZE as u64) * 8;
        let sky = (SKY_VIEW_WIDTH as u64) * (SKY_VIEW_HEIGHT as u64) * 8;
        let aerial = (AERIAL_LUT_SIZE as u64).pow(3) * 8;
        let shape = (CLOUD_SHAPE_SIZE as u64).pow(3) * 4;
        let detail = (CLOUD_DETAIL_SIZE as u64).pow(3) * 4;
        let shadow = (CLOUD_SHADOW_SIZE as u64) * (CLOUD_SHADOW_SIZE as u64) * 8;
        let uniforms = std::mem::size_of::<AtmosphereUniforms>() as u64;
        trans + ms + sky + aerial + shape + detail + shadow + uniforms
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        self.stats.tracked_vram_bytes
    }

    pub fn stats(&self) -> AtmosphereStats {
        self.stats
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_dispatch(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        config: &AtmosphereConfig,
        clouds: &VolumetricCloudsConfig,
        camera_pos: [f32; 3],
        sun_dir: [f32; 3],
        sun_color: [f32; 3],
        sun_intensity: f32,
        inv_vp: glam::Mat4,
        frame_index: u32,
    ) {
        let cfg = config.sanitized();
        let clouds_on = clouds.coverage > 0.001;
        let uniforms = AtmosphereUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            camera_pos_exposure: [camera_pos[0], camera_pos[1], camera_pos[2], cfg.sky_exposure],
            sun_dir_intensity: [sun_dir[0], sun_dir[1], sun_dir[2], sun_intensity.max(0.0)],
            sun_color_radius: [
                sun_color[0].max(0.0),
                sun_color[1].max(0.0),
                sun_color[2].max(0.0),
                cfg.sun_angular_radius_rad,
            ],
            radii_rayleigh_h: [
                cfg.planet_radius_km,
                cfg.atmosphere_top_radius_km,
                cfg.rayleigh_scale_height_km,
                cfg.mie_scale_height_km,
            ],
            rayleigh_scat_mie_g: [
                cfg.rayleigh_scattering_km[0],
                cfg.rayleigh_scattering_km[1],
                cfg.rayleigh_scattering_km[2],
                cfg.mie_anisotropy_g,
            ],
            mie_ext_ozone: [
                cfg.mie_scattering_km,
                cfg.mie_absorption_km,
                cfg.ozone_center_km,
                cfg.ozone_half_width_km,
            ],
            ozone_abs_aerial_km: [
                cfg.ozone_absorption_km[0],
                cfg.ozone_absorption_km[1],
                cfg.ozone_absorption_km[2],
                cfg.aerial_perspective_km,
            ],
            ground_albedo_aerial_str: [
                cfg.ground_albedo[0],
                cfg.ground_albedo[1],
                cfg.ground_albedo[2],
                cfg.aerial_perspective_strength,
            ],
            flags_and_fx: [
                if cfg.enabled { 1.0 } else { 0.0 },
                cfg.night_star_intensity,
                cfg.cloud_shadow_strength,
                frame_index as f32,
            ],
            cloud_shadow_bounds: [
                camera_pos[0],
                camera_pos[2],
                1500.0,
                if clouds_on { 1.0 } else { 0.0 },
            ],
            cloud_params_extra: [
                clouds.coverage.clamp(0.0, 1.0),
                clouds.density.max(0.05),
                clouds.altitude_m.max(200.0),
                clouds.time_s,
            ],
            cloud_wind_extra: [
                clouds.wind_xz[0],
                clouds.wind_xz[1],
                clouds.silver_lining.clamp(0.0, 2.5),
                clouds.steps.clamp(8, 32) as f32,
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&uniforms));

        let (static_dirty, dynamic_dirty) = self.cache.evaluate(
            &cfg,
            camera_pos,
            sun_dir,
            sun_color,
            sun_intensity,
            inv_vp,
        );
        let need_shadow_pass = clouds_on || !self.cloud_shadow_cleared;
        if !static_dirty && !dynamic_dirty && !need_shadow_pass {
            self.stats.static_luts_dirty = false;
            self.stats.dynamic_luts_dirty = false;
            return;
        }

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-atmosphere-luts"),
                timestamp_writes: None,
            });
            if static_dirty {
                pass.set_pipeline(&self.transmittance_pipe);
                pass.set_bind_group(0, &self.transmittance_bg, &[]);
                pass.dispatch_workgroups(TRANSMITTANCE_WIDTH / 8, TRANSMITTANCE_HEIGHT / 8, 1);
                self.stats.transmittance_dispatches += 1;

                pass.set_pipeline(&self.multi_scatter_pipe);
                pass.set_bind_group(0, &self.multi_scatter_bg, &[]);
                pass.dispatch_workgroups(MULTI_SCATTER_SIZE, MULTI_SCATTER_SIZE, 1);
                self.stats.multi_scatter_dispatches += 1;
            }
            if dynamic_dirty {
                pass.set_pipeline(&self.sky_view_pipe);
                pass.set_bind_group(0, &self.sky_view_bg, &[]);
                pass.dispatch_workgroups(
                    SKY_VIEW_WIDTH.div_ceil(8),
                    SKY_VIEW_HEIGHT.div_ceil(8),
                    1,
                );
                self.stats.sky_view_dispatches += 1;

                pass.set_pipeline(&self.aerial_pipe);
                pass.set_bind_group(0, &self.aerial_bg, &[]);
                pass.dispatch_workgroups(
                    AERIAL_LUT_SIZE / 4,
                    AERIAL_LUT_SIZE / 4,
                    AERIAL_LUT_SIZE / 4,
                );
                self.stats.aerial_perspective_dispatches += 1;
            }
            if clouds_on {
                pass.set_pipeline(&self.cloud_shadow_pipe);
                pass.set_bind_group(0, &self.cloud_shadow_bg, &[]);
                pass.dispatch_workgroups(CLOUD_SHADOW_SIZE / 8, CLOUD_SHADOW_SIZE / 8, 1);
                self.stats.cloud_shadow_dispatches += 1;
                self.cloud_shadow_cleared = false;
            } else if !self.cloud_shadow_cleared {
                pass.set_pipeline(&self.cloud_shadow_clear_pipe);
                pass.set_bind_group(0, &self.cloud_shadow_bg, &[]);
                pass.dispatch_workgroups(CLOUD_SHADOW_SIZE / 8, CLOUD_SHADOW_SIZE / 8, 1);
                self.stats.cloud_shadow_dispatches += 1;
                self.cloud_shadow_cleared = true;
            }
        }

        if cfg.enabled && (static_dirty || dynamic_dirty) {
            self.cache.mark_dispatched(
                &cfg,
                camera_pos,
                sun_dir,
                sun_color,
                sun_intensity,
                inv_vp,
            );
        }
        self.stats.static_luts_dirty = false;
        self.stats.dynamic_luts_dirty = false;
    }

    /// Composite Bruneton physical sky + sun disk + volumetric clouds directly into linear HDR
    /// on sky pixels (`depth >= 1.0`) BEFORE TAA / CinemaPost so sky, clouds, bloom, auto-exposure,
    /// and AgX work together seamlessly.
    pub fn render_sky_hdr(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth_view: &wgpu::TextureView,
        hdr_target: &wgpu::TextureView,
    ) {
        let depth_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-sky-hdr-depth-bg"),
            layout: &self.sky_hdr_depth_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth_view),
            }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-sky-hdr-composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_target,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(&self.sky_hdr_pipe);
        pass.set_bind_group(0, &self.post_bind_group, &[]);
        pass.set_bind_group(1, &depth_bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

const SKY_HDR_COMPOSITE_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var trans_lut: texture_2d<f32>;
@group(0) @binding(2) var sky_view_lut: texture_2d<f32>;
@group(0) @binding(4) var atmos_samp: sampler;
@group(0) @binding(5) var sky_samp: sampler;
@group(0) @binding(6) var cloud_shape: texture_3d<f32>;
@group(0) @binding(8) var cloud_samp: sampler;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

struct SkyVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky_hdr(@builtin(vertex_index) vid: u32) -> SkyVsOut {
    let pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let p = pts[vid];
    var out: SkyVsOut;
    out.clip = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

@fragment
fn fs_sky_hdr(in: SkyVsOut) -> @location(0) vec4<f32> {
    let ddim = vec2<i32>(textureDimensions(scene_depth));
    let px = clamp(vec2<i32>(in.uv * vec2<f32>(ddim)), vec2<i32>(0), ddim - vec2<i32>(1));
    let depth = textureLoad(scene_depth, px, 0);
    if depth < 0.99999 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let ndc = vec4<f32>(in.uv.x * 2.0 - 1.0, (1.0 - in.uv.y) * 2.0 - 1.0, 1.0, 1.0);
    let wp = atmos.inv_view_proj * ndc;
    let world_far = wp.xyz / max(wp.w, 1.0e-5);
    let dir = normalize(world_far - atmos.camera_pos_exposure.xyz);
    let sun_dir = normalize(atmos.sun_dir_intensity.xyz);

    // Sample Bruneton Sky-View LUT with non-linear horizon mapping.
    let az = atan2(dir.z, dir.x);
    let u_sky = fract(az / TAU + 1.0);
    let elev = asin(clamp(dir.y, -1.0, 1.0));
    let s_elev = select(-1.0, 1.0, elev >= 0.0);
    let v_sky = 0.5 + 0.5 * s_elev * sqrt(abs(elev) / (0.5 * PI));
    var sky = textureSampleLevel(sky_view_lut, sky_samp, vec2<f32>(u_sky, clamp(v_sky, 0.002, 0.998)), 0.0).rgb;

    // Physical solar disk attenuated by atmosphere transmittance.
    let cos_sun = dot(dir, sun_dir);
    let sun_rad = max(atmos.sun_color_radius.w, 0.008);
    let disk = smoothstep(cos(sun_rad * 1.4), cos(sun_rad * 0.7), cos_sun);
    if disk > 0.001 {
        let sun_col = atmos.sun_color_radius.rgb * atmos.sun_dir_intensity.w * 12.0;
        sky += sun_col * disk;
    }

    // 8-step ray-marched volumetric cumulus cloud layer with Beer-Powder & Henyey-Greenstein silver lining.
    let cov = atmos.cloud_params_extra.x;
    if cov > 0.01 && dir.y > 0.015 {
        let alt_base = max(atmos.cloud_params_extra.z, 250.0);
        let thickness = alt_base * 0.65;
        let t0 = alt_base / max(dir.y, 0.04);
        let t1 = (alt_base + thickness) / max(dir.y, 0.04);
        let t_start = min(t0, 16000.0);
        let t_end = min(t1, 26000.0);
        let dt = max((t_end - t_start) / 8.0, 12.0);
        let t_s = atmos.cloud_params_extra.w;
        let wind = atmos.cloud_wind_extra.xy * t_s * 22.0;
        let density_mul = max(atmos.cloud_params_extra.y, 0.25);

        // Dual-lobe Henyey-Greenstein phase (forward silver lining + soft back-scatter)
        let g = clamp(atmos.cloud_wind_extra.z, 0.2, 0.85);
        let g2 = g * g;
        let hg_fwd = (1.0 - g2) / max(4.0 * PI * pow(1.0 + g2 - 2.0 * g * cos_sun, 1.5), 0.05);
        let phase = mix(0.35, min(hg_fwd * 3.8, 3.2), 0.65);

        let sun_rgb = atmos.sun_color_radius.rgb * max(atmos.sun_dir_intensity.w, 0.45);
        var trans = 1.0;
        var light_acc = vec3<f32>(0.0);

        for (var i = 0u; i < 8u; i += 1u) {
            let h_frac = (f32(i) + 0.5) / 8.0;
            let p_c = atmos.camera_pos_exposure.xyz + dir * (t_start + (f32(i) + 0.5) * dt);
            let h_prof = smoothstep(0.0, 0.22, h_frac) * smoothstep(1.0, 0.55, h_frac);
            let uvw = vec3<f32>((p_c.x + wind.x) * 0.00016, h_frac * 0.85 + 0.08, (p_c.z + wind.y) * 0.00016);
            let n_s = textureSampleLevel(cloud_shape, cloud_samp, uvw, 0.0);
            let fbm = n_s.r * 0.62 + n_s.g * 0.24 + n_s.b * 0.14;
            let thresh = mix(0.76, 0.30, cov);
            let dens = clamp((fbm - thresh) / max(1.0 - thresh, 0.12), 0.0, 1.0) * h_prof * density_mul;
            if dens > 0.002 {
                // Single-tap sun-ward optical depth for Beer-Powder self-shadowing
                let p_sun = p_c + sun_dir * (thickness * 0.32);
                let uvw_s = vec3<f32>((p_sun.x + wind.x) * 0.00016, clamp(h_frac + 0.28, 0.05, 0.95), (p_sun.z + wind.y) * 0.00016);
                let d_sun = clamp((textureSampleLevel(cloud_shape, cloud_samp, uvw_s, 0.0).r - thresh) / max(1.0 - thresh, 0.12), 0.0, 1.0);
                let beer = exp(-d_sun * 2.6);
                let powder = 1.0 - exp(-dens * 3.5);
                let lit = sun_rgb * (0.28 + 1.35 * beer * powder * phase) + sky * (0.38 + 0.25 * h_frac);
                let step_alpha = 1.0 - exp(-dens * dt * 0.0018);
                light_acc += trans * lit * step_alpha;
                trans *= (1.0 - step_alpha);
                if trans < 0.03 {
                    break;
                }
            }
        }
        let horizon_fade = smoothstep(0.015, 0.16, dir.y);
        let cloud_alpha = clamp((1.0 - trans) * horizon_fade, 0.0, 0.96);
        sky = sky * (1.0 - cloud_alpha) + light_acc * horizon_fade;
    }

    return vec4<f32>(max(sky, vec3<f32>(0.0)), 1.0);
}
"#;

const ATMOS_COMMON_WGSL: &str = r#"
struct AtmosphereUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_exposure: vec4<f32>,
    sun_dir_intensity: vec4<f32>,
    sun_color_radius: vec4<f32>,
    radii_rayleigh_h: vec4<f32>,
    rayleigh_scat_mie_g: vec4<f32>,
    mie_ext_ozone: vec4<f32>,
    ozone_abs_aerial_km: vec4<f32>,
    ground_albedo_aerial_str: vec4<f32>,
    flags_and_fx: vec4<f32>,
    cloud_shadow_bounds: vec4<f32>,
    cloud_params_extra: vec4<f32>,
    cloud_wind_extra: vec4<f32>,
};

const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

fn ray_sphere_intersect_nearest(r: f32, mu: f32, rad: f32) -> f32 {
    let b = r * mu;
    let c = r * r - rad * rad;
    let disc = b * b - c;
    if disc < 0.0 {
        return -1.0;
    }
    let s = sqrt(disc);
    let t0 = -b - s;
    let t1 = -b + s;
    if t0 >= 0.0 {
        return t0;
    }
    return t1;
}

fn ray_intersects_ground(r: f32, mu: f32, r_bot: f32) -> bool {
    return mu < 0.0 && (r * r * (mu * mu - 1.0) + r_bot * r_bot) >= 0.0;
}

fn transmittance_uv_from_r_mu(r: f32, mu: f32, r_bot: f32, r_top: f32) -> vec2<f32> {
    let h = sqrt(max(r_top * r_top - r_bot * r_bot, 1.0e-4));
    let rho = sqrt(max(r * r - r_bot * r_bot, 0.0));
    let disc = max(r * r * (mu * mu - 1.0) + r_top * r_top, 0.0);
    let d = max(-r * mu + sqrt(disc), 0.0);
    let d_min = r_top - r;
    let d_max = rho + h;
    let u = clamp((d - d_min) / max(d_max - d_min, 1.0e-5), 0.0, 1.0);
    let v = clamp(rho / h, 0.0, 1.0);
    return vec2<f32>(u, v);
}

fn medium_extinction(h_km: f32, u: AtmosphereUniforms) -> vec3<f32> {
    let h = max(h_km, 0.0);
    let d_r = exp(-h / max(u.radii_rayleigh_h.z, 0.1));
    let d_m = exp(-h / max(u.radii_rayleigh_h.w, 0.05));
    let d_o = max(0.0, 1.0 - abs(h - u.mie_ext_ozone.z) / max(u.mie_ext_ozone.w, 0.1));
    let mie_ext = u.mie_ext_ozone.x + u.mie_ext_ozone.y;
    return u.rayleigh_scat_mie_g.xyz * d_r + vec3<f32>(mie_ext * d_m) + u.ozone_abs_aerial_km.xyz * d_o;
}

fn medium_scattering_rm(h_km: f32, u: AtmosphereUniforms) -> array<vec3<f32>, 2> {
    let h = max(h_km, 0.0);
    let d_r = exp(-h / max(u.radii_rayleigh_h.z, 0.1));
    let d_m = exp(-h / max(u.radii_rayleigh_h.w, 0.05));
    return array<vec3<f32>, 2>(
        u.rayleigh_scat_mie_g.xyz * d_r,
        vec3<f32>(u.mie_ext_ozone.x * d_m),
    );
}

fn rayleigh_phase(cos_theta: f32) -> f32 {
    return (3.0 / (16.0 * PI)) * (1.0 + cos_theta * cos_theta);
}

fn mie_hg_phase(cos_theta: f32, g_in: f32) -> f32 {
    let g = clamp(g_in, -0.95, 0.99);
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1.0e-4);
    return (1.0 - g2) / (4.0 * PI * denom * sqrt(denom));
}
"#;

const TRANSMITTANCE_CS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var out_lut: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_transmittance(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 256u || gid.y >= 64u {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / vec2<f32>(256.0, 64.0);
    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let h = sqrt(max(r_top * r_top - r_bot * r_bot, 1.0e-4));
    let rho = h * uv.y;
    let r = sqrt(rho * rho + r_bot * r_bot);
    let d_min = r_top - r;
    let d_max = rho + h;
    let d = d_min + uv.x * (d_max - d_min);
    var mu = 1.0;
    if d > 1.0e-5 {
        mu = clamp((h * h - rho * rho - d * d) / (2.0 * r * d), -1.0, 1.0);
    }

    let steps = 40u;
    let dt = d / f32(steps);
    var tau = vec3<f32>(0.0);
    for (var i = 0u; i < steps; i += 1u) {
        let t = (f32(i) + 0.5) * dt;
        let r_s = sqrt(max(r * r + t * t + 2.0 * r * t * mu, r_bot * r_bot));
        tau += medium_extinction(r_s - r_bot, atmos) * dt;
    }
    let tr = exp(-tau);
    textureStore(out_lut, vec2<i32>(gid.xy), vec4<f32>(tr, 1.0));
}
"#;

const MULTI_SCATTER_CS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var trans_lut: texture_2d<f32>;
@group(0) @binding(2) var lut_samp: sampler;
@group(0) @binding(3) var out_ms: texture_storage_2d<rgba16float, write>;

var<workgroup> shared_l: array<vec3<f32>, 64>;
var<workgroup> shared_fms: array<vec3<f32>, 64>;

@compute @workgroup_size(1, 1, 64)
fn cs_multi_scatter(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    if wid.x >= 32u || wid.y >= 32u {
        return;
    }
    let uv = (vec2<f32>(wid.xy) + 0.5) / 32.0;
    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let r = clamp(r_bot + uv.y * (r_top - r_bot), r_bot + 0.002, r_top - 0.002);
    let mu_sun = clamp(uv.x * 2.0 - 1.0, -1.0, 1.0);
    let sun_dir = vec3<f32>(sqrt(max(1.0 - mu_sun * mu_sun, 0.0)), mu_sun, 0.0);

    let idx = lid.z;
    let z_dir = 1.0 - (2.0 * (f32(idx) + 0.5)) / 64.0;
    let r_xy = sqrt(max(1.0 - z_dir * z_dir, 0.0));
    let phi = f32(idx) * 2.39996323;
    let wi = vec3<f32>(r_xy * cos(phi), z_dir, r_xy * sin(phi));

    let t_top = ray_sphere_intersect_nearest(r, wi.y, r_top);
    let hit_gnd = ray_intersects_ground(r, wi.y, r_bot);
    let t_gnd = select(1.0e9, ray_sphere_intersect_nearest(r, wi.y, r_bot), hit_gnd);
    let t_max = max(min(select(1.0e9, t_top, t_top > 0.0), select(1.0e9, t_gnd, t_gnd > 0.0)), 0.0);

    let steps = 20u;
    let dt = t_max / f32(steps);
    var throughput = vec3<f32>(1.0);
    var l_2nd = vec3<f32>(0.0);
    var f_ms = vec3<f32>(0.0);
    let pos0 = vec3<f32>(0.0, r, 0.0);
    let iso = 1.0 / (4.0 * PI);

    for (var s = 0u; s < steps; s += 1u) {
        let t = (f32(s) + 0.5) * dt;
        let p = pos0 + wi * t;
        let r_s = length(p);
        let h_s = r_s - r_bot;
        let ext = medium_extinction(h_s, atmos);
        let scat = medium_scattering_rm(h_s, atmos);
        let sigma_s = scat[0] + scat[1];
        let step_t = exp(-ext * dt);

        let up_s = p / max(r_s, 1.0e-5);
        let mu_s = dot(up_s, sun_dir);
        var t_sun = vec3<f32>(0.0);
        if !ray_intersects_ground(r_s, mu_s, r_bot) {
            let tuv = transmittance_uv_from_r_mu(r_s, mu_s, r_bot, r_top);
            t_sun = textureSampleLevel(trans_lut, lut_samp, tuv, 0.0).rgb;
        }
        let s_in = t_sun * sigma_s * iso;
        let s_int = (s_in - s_in * step_t) / max(ext, vec3<f32>(1.0e-6));
        let ms_in = sigma_s * iso;
        let ms_int = (ms_in - ms_in * step_t) / max(ext, vec3<f32>(1.0e-6));

        l_2nd += throughput * s_int;
        f_ms += throughput * ms_int;
        throughput *= step_t;
    }

    if hit_gnd && t_gnd > 0.0 && t_gnd < t_top {
        let p_gnd = pos0 + wi * t_gnd;
        let up_g = normalize(p_gnd);
        let mu_g = dot(up_g, sun_dir);
        if mu_g > 0.0 {
            let tuv_g = transmittance_uv_from_r_mu(r_bot, mu_g, r_bot, r_top);
            let t_sun_g = textureSampleLevel(trans_lut, lut_samp, tuv_g, 0.0).rgb;
            l_2nd += throughput * t_sun_g * mu_g * (atmos.ground_albedo_aerial_str.xyz / PI);
        }
    }

    shared_l[idx] = l_2nd;
    shared_fms[idx] = f_ms;
    workgroupBarrier();

    if idx == 0u {
        var l_sum = vec3<f32>(0.0);
        var f_sum = vec3<f32>(0.0);
        for (var k = 0u; k < 64u; k += 1u) {
            l_sum += shared_l[k];
            f_sum += shared_fms[k];
        }
        let domega = (4.0 * PI) / 64.0;
        l_sum *= domega;
        f_sum *= domega;
        let psi = l_sum / max(vec3<f32>(1.0) - f_sum, vec3<f32>(0.05));
        textureStore(out_ms, vec2<i32>(wid.xy), vec4<f32>(psi, 1.0));
    }
}
"#;

const SKY_VIEW_CS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var trans_lut: texture_2d<f32>;
@group(0) @binding(2) var ms_lut: texture_2d<f32>;
@group(0) @binding(3) var lut_samp: sampler;
@group(0) @binding(4) var out_sky: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_sky_view(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 192u || gid.y >= 108u {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / vec2<f32>(192.0, 108.0);
    let phi = (uv.x - 0.5) * TAU;
    let v_c = uv.y - 0.5;
    let sgn = select(-1.0, 1.0, v_c >= 0.0);
    let l_ang = sgn * (v_c * 2.0) * (v_c * 2.0) * (PI * 0.5);
    let cos_l = cos(l_ang);
    let ray_dir = vec3<f32>(cos_l * cos(phi), sin(l_ang), cos_l * sin(phi));

    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let cam_alt_km = max(atmos.camera_pos_exposure.y * 0.001, 0.002);
    let r_cam = clamp(r_bot + cam_alt_km, r_bot + 0.002, r_top - 0.01);

    let t_top = ray_sphere_intersect_nearest(r_cam, ray_dir.y, r_top);
    let hit_gnd = ray_intersects_ground(r_cam, ray_dir.y, r_bot);
    let t_gnd = select(1.0e9, ray_sphere_intersect_nearest(r_cam, ray_dir.y, r_bot), hit_gnd);
    let t_max = max(min(select(1.0e9, t_top, t_top > 0.0), select(1.0e9, t_gnd, t_gnd > 0.0)), 0.0);

    let sun_d = normalize(select(vec3<f32>(0.0, 1.0, 0.0), atmos.sun_dir_intensity.xyz, dot(atmos.sun_dir_intensity.xyz, atmos.sun_dir_intensity.xyz) > 1.0e-5));
    let sun_lum = atmos.sun_color_radius.xyz * (atmos.sun_dir_intensity.w * 2.2);
    let cos_theta = dot(ray_dir, sun_d);
    let phase_r = rayleigh_phase(cos_theta);
    let phase_m = mie_hg_phase(cos_theta, atmos.rayleigh_scat_mie_g.w);

    let steps = 32u;
    let dt = t_max / f32(steps);
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    let pos0 = vec3<f32>(0.0, r_cam, 0.0);

    for (var s = 0u; s < steps; s += 1u) {
        let t = (f32(s) + 0.5) * dt;
        let p = pos0 + ray_dir * t;
        let r_s = length(p);
        let h_s = r_s - r_bot;
        let ext = medium_extinction(h_s, atmos);
        let scat = medium_scattering_rm(h_s, atmos);
        let step_t = exp(-ext * dt);

        let up_s = p / max(r_s, 1.0e-5);
        let mu_s = dot(up_s, sun_d);
        var t_sun = vec3<f32>(0.0);
        if !ray_intersects_ground(r_s, mu_s, r_bot) {
            let tuv = transmittance_uv_from_r_mu(r_s, mu_s, r_bot, r_top);
            t_sun = textureSampleLevel(trans_lut, lut_samp, tuv, 0.0).rgb;
        }
        let ms_uv = vec2<f32>(
            clamp(mu_s * 0.5 + 0.5, 0.0, 1.0),
            clamp((r_s - r_bot) / max(r_top - r_bot, 1.0e-4), 0.0, 1.0),
        );
        let psi_ms = textureSampleLevel(ms_lut, lut_samp, ms_uv, 0.0).rgb;
        let single = t_sun * (scat[0] * phase_r + scat[1] * phase_m);
        let multi = psi_ms * (scat[0] + scat[1]);
        let s_in = sun_lum * (single + multi);
        let s_int = (s_in - s_in * step_t) / max(ext, vec3<f32>(1.0e-6));

        radiance += throughput * s_int;
        throughput *= step_t;
    }

    if hit_gnd && t_gnd > 0.0 && t_gnd < t_top {
        let p_g = pos0 + ray_dir * t_gnd;
        let mu_g = dot(normalize(p_g), sun_d);
        if mu_g > 0.0 {
            let tuv_g = transmittance_uv_from_r_mu(r_bot, mu_g, r_bot, r_top);
            let t_sun_g = textureSampleLevel(trans_lut, lut_samp, tuv_g, 0.0).rgb;
            radiance += throughput * sun_lum * t_sun_g * mu_g * (atmos.ground_albedo_aerial_str.xyz / PI);
        }
    }

    textureStore(out_sky, vec2<i32>(gid.xy), vec4<f32>(max(radiance, vec3<f32>(0.0)), 1.0));
}
"#;

const AERIAL_CS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var trans_lut: texture_2d<f32>;
@group(0) @binding(2) var ms_lut: texture_2d<f32>;
@group(0) @binding(3) var lut_samp: sampler;
@group(0) @binding(4) var out_aerial: texture_storage_3d<rgba16float, write>;

@compute @workgroup_size(4, 4, 4)
fn cs_aerial(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 32u || gid.y >= 32u || gid.z >= 32u {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / 32.0;
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, 0.99, 1.0);
    let wpos4 = atmos.inv_view_proj * ndc;
    let wpos = wpos4.xyz / max(wpos4.w, 1.0e-6);
    let ray_dir = normalize(wpos - atmos.camera_pos_exposure.xyz);

    let slice_t = (f32(gid.z) + 0.5) / 32.0;
    let max_dist_km = slice_t * slice_t * max(atmos.ozone_abs_aerial_km.w, 0.05);

    let r_bot = atmos.radii_rayleigh_h.x;
    let r_top = atmos.radii_rayleigh_h.y;
    let cam_alt_km = max(atmos.camera_pos_exposure.y * 0.001, 0.002);
    let r_cam = clamp(r_bot + cam_alt_km, r_bot + 0.002, r_top - 0.01);

    let t_top = ray_sphere_intersect_nearest(r_cam, ray_dir.y, r_top);
    let hit_gnd = ray_intersects_ground(r_cam, ray_dir.y, r_bot);
    let t_gnd = select(1.0e9, ray_sphere_intersect_nearest(r_cam, ray_dir.y, r_bot), hit_gnd);
    let t_max = clamp(max_dist_km, 0.0, max(min(select(1.0e9, t_top, t_top > 0.0), select(1.0e9, t_gnd, t_gnd > 0.0)), 0.0));

    let sun_d = normalize(select(vec3<f32>(0.0, 1.0, 0.0), atmos.sun_dir_intensity.xyz, dot(atmos.sun_dir_intensity.xyz, atmos.sun_dir_intensity.xyz) > 1.0e-5));
    let sun_lum = atmos.sun_color_radius.xyz * (atmos.sun_dir_intensity.w * 2.2);
    let cos_theta = dot(ray_dir, sun_d);
    let phase_r = rayleigh_phase(cos_theta);
    let phase_m = mie_hg_phase(cos_theta, atmos.rayleigh_scat_mie_g.w);

    let steps = 16u;
    let dt = t_max / f32(steps);
    var throughput = vec3<f32>(1.0);
    var inscatter = vec3<f32>(0.0);
    let pos0 = vec3<f32>(0.0, r_cam, 0.0);

    for (var s = 0u; s < steps; s += 1u) {
        let t = (f32(s) + 0.5) * dt;
        let p = pos0 + ray_dir * t;
        let r_s = length(p);
        let h_s = r_s - r_bot;
        let ext = medium_extinction(h_s, atmos);
        let scat = medium_scattering_rm(h_s, atmos);
        let step_t = exp(-ext * dt);

        let up_s = p / max(r_s, 1.0e-5);
        let mu_s = dot(up_s, sun_d);
        var t_sun = vec3<f32>(0.0);
        if !ray_intersects_ground(r_s, mu_s, r_bot) {
            let tuv = transmittance_uv_from_r_mu(r_s, mu_s, r_bot, r_top);
            t_sun = textureSampleLevel(trans_lut, lut_samp, tuv, 0.0).rgb;
        }
        let ms_uv = vec2<f32>(
            clamp(mu_s * 0.5 + 0.5, 0.0, 1.0),
            clamp((r_s - r_bot) / max(r_top - r_bot, 1.0e-4), 0.0, 1.0),
        );
        let psi_ms = textureSampleLevel(ms_lut, lut_samp, ms_uv, 0.0).rgb;
        let single = t_sun * (scat[0] * phase_r + scat[1] * phase_m);
        let multi = psi_ms * (scat[0] + scat[1]);
        let s_in = sun_lum * (single + multi);
        let s_int = (s_in - s_in * step_t) / max(ext, vec3<f32>(1.0e-6));

        inscatter += throughput * s_int;
        throughput *= step_t;
    }

    let mean_t = dot(throughput, vec3<f32>(0.3333333));
    textureStore(out_aerial, vec3<i32>(gid), vec4<f32>(max(inscatter, vec3<f32>(0.0)), clamp(mean_t, 0.0, 1.0)));
}
"#;

const CLOUD_NOISE_CS_WGSL: &str = r#"
@group(0) @binding(0) var out_tex: texture_storage_3d<rgba8unorm, write>;

fn hash3(p_in: vec3<i32>, period: i32) -> vec3<f32> {
    let w = ((p_in % period) + period) % period;
    var q = vec3<u32>(u32(w.x), u32(w.y), u32(w.z));
    q = q * vec3<u32>(1597334677u, 3812015801u, 2798796415u);
    let n = (q.x ^ q.y ^ q.z) * 1597334677u;
    let r = vec3<u32>(n, n * 1664525u + 1013904223u, n * 2246822519u + 3266489917u);
    return vec3<f32>(
        f32(r.x & 0xffffu) / 65535.0,
        f32(r.y & 0xffffu) / 65535.0,
        f32(r.z & 0xffffu) / 65535.0,
    );
}

fn worley_3d(uvw: vec3<f32>, period: i32) -> f32 {
    let p = uvw * f32(period);
    let cell = vec3<i32>(floor(p));
    let frac = fract(p);
    var min_d2 = 4.0;
    for (var dz = -1; dz <= 1; dz += 1) {
        for (var dy = -1; dy <= 1; dy += 1) {
            for (var dx = -1; dx <= 1; dx += 1) {
                let off = vec3<i32>(dx, dy, dz);
                let pt = hash3(cell + off, period) + vec3<f32>(off);
                let diff = pt - frac;
                min_d2 = min(min_d2, dot(diff, diff));
            }
        }
    }
    return clamp(1.0 - sqrt(min_d2), 0.0, 1.0);
}

fn value_noise_3d(uvw: vec3<f32>, period: i32) -> f32 {
    let p = uvw * f32(period);
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let c000 = hash3(i + vec3<i32>(0, 0, 0), period).x;
    let c100 = hash3(i + vec3<i32>(1, 0, 0), period).x;
    let c010 = hash3(i + vec3<i32>(0, 1, 0), period).x;
    let c110 = hash3(i + vec3<i32>(1, 1, 0), period).x;
    let c001 = hash3(i + vec3<i32>(0, 0, 1), period).x;
    let c101 = hash3(i + vec3<i32>(1, 0, 1), period).x;
    let c011 = hash3(i + vec3<i32>(0, 1, 1), period).x;
    let c111 = hash3(i + vec3<i32>(1, 1, 1), period).x;
    return mix(
        mix(mix(c000, c100, u.x), mix(c010, c110, u.x), u.y),
        mix(mix(c001, c101, u.x), mix(c011, c111, u.x), u.y),
        u.z,
    );
}

fn perlin_fbm_3d(uvw: vec3<f32>, base_p: i32) -> f32 {
    return value_noise_3d(uvw, base_p) * 0.55
        + value_noise_3d(uvw, base_p * 2) * 0.28
        + value_noise_3d(uvw, base_p * 4) * 0.17;
}

@compute @workgroup_size(4, 4, 4)
fn cs_cloud_shape(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 64u || gid.y >= 64u || gid.z >= 64u {
        return;
    }
    let uvw = (vec3<f32>(gid) + 0.5) / 64.0;
    let p_fbm = perlin_fbm_3d(uvw, 4);
    let w0 = worley_3d(uvw, 4);
    let w1 = worley_3d(uvw, 8);
    let w2 = worley_3d(uvw, 16);
    let perlin_worley = clamp(mix(w0, p_fbm, 0.52) + 0.12 * (w1 - 0.5), 0.0, 1.0);
    textureStore(out_tex, vec3<i32>(gid), vec4<f32>(perlin_worley, w0, w1, w2));
}

@compute @workgroup_size(4, 4, 4)
fn cs_cloud_detail(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 32u || gid.y >= 32u || gid.z >= 32u {
        return;
    }
    let uvw = (vec3<f32>(gid) + 0.5) / 32.0;
    let w0 = worley_3d(uvw, 4);
    let w1 = worley_3d(uvw, 8);
    let w2 = worley_3d(uvw, 16);
    let fbm = w0 * 0.58 + w1 * 0.28 + w2 * 0.14;
    textureStore(out_tex, vec3<i32>(gid), vec4<f32>(w0, w1, w2, fbm));
}
"#;

const CLOUD_SHADOW_CS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> atmos: AtmosphereUniforms;
@group(0) @binding(1) var cloud_shape_lut: texture_3d<f32>;
@group(0) @binding(2) var noise_samp: sampler;
@group(0) @binding(3) var out_shadow: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_cloud_shadow_clear(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 128u || gid.y >= 128u {
        return;
    }
    textureStore(out_shadow, vec2<i32>(gid.xy), vec4<f32>(1.0, 1.0, 1.0, 1.0));
}

@compute @workgroup_size(8, 8, 1)
fn cs_cloud_shadow(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= 128u || gid.y >= 128u {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / 128.0;
    let half_ext = max(atmos.cloud_shadow_bounds.z, 100.0);
    let world_xz = atmos.cloud_shadow_bounds.xy + (uv * 2.0 - 1.0) * half_ext;

    let sun_raw = select(vec3<f32>(0.4, 0.85, 0.35), atmos.sun_dir_intensity.xyz, dot(atmos.sun_dir_intensity.xyz, atmos.sun_dir_intensity.xyz) > 1.0e-5);
    let sun_d = normalize(sun_raw);
    if sun_d.y <= 0.02 || atmos.cloud_params_extra.x <= 0.001 {
        textureStore(out_shadow, vec2<i32>(gid.xy), vec4<f32>(1.0, 1.0, 1.0, 1.0));
        return;
    }

    let alt_base = max(atmos.cloud_params_extra.z, 200.0);
    let thickness = alt_base * 0.75;
    let coverage = clamp(atmos.cloud_params_extra.x, 0.0, 1.0);
    let density_mul = max(atmos.cloud_params_extra.y, 0.05);
    let wind_off = vec3<f32>(atmos.cloud_wind_extra.x, 0.0, atmos.cloud_wind_extra.y) * atmos.cloud_params_extra.w;
    let sun_slope = vec2<f32>(sun_d.x, sun_d.z) / max(sun_d.y, 0.14);

    let steps = 8u;
    let dh = thickness / f32(steps);
    var tau = 0.0;
    for (var i = 0u; i < steps; i += 1u) {
        let h_frac = (f32(i) + 0.5) / f32(steps);
        let h_m = alt_base + h_frac * thickness;
        let xz = world_xz + sun_slope * h_m;
        let p = vec3<f32>(xz.x, h_m, xz.y);
        let height_profile = smoothstep(0.0, 0.18, h_frac) * smoothstep(1.0, 0.55, h_frac);
        let uvw = (p + wind_off) * 0.00022;
        let s = textureSampleLevel(cloud_shape_lut, noise_samp, uvw, 0.0);
        let fbm = s.r * 0.62 + s.g * 0.23 + s.b * 0.10 + s.a * 0.05;
        let thresh = mix(0.76, 0.28, coverage);
        let d = clamp((fbm - thresh) / max(1.0 - thresh, 0.12), 0.0, 1.0) * height_profile * density_mul;
        tau += d * dh * 0.0024;
    }
    let tr = exp(-tau);
    textureStore(out_shadow, vec2<i32>(gid.xy), vec4<f32>(tr, tr, tr, 1.0));
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmosphere_config_defaults_and_sanitization() {
        let cfg = AtmosphereConfig::default();
        assert!(!cfg.enabled);
        assert!(cfg.planet_radius_km < cfg.atmosphere_top_radius_km);
        assert!((cfg.planet_radius_km - 6360.0).abs() < 1e-4);
        assert!((cfg.atmosphere_top_radius_km - 6460.0).abs() < 1e-4);
        assert!((cfg.mie_anisotropy_g - 0.80).abs() < 1e-5);
        assert!(cfg.rayleigh_scattering_km[2] > cfg.rayleigh_scattering_km[0]);

        let dirty = AtmosphereConfig {
            planet_radius_km: f32::NAN,
            atmosphere_top_radius_km: 10.0,
            mie_anisotropy_g: 5.0,
            sky_exposure: -3.0,
            ..cfg
        }
        .sanitized();
        assert!(dirty.planet_radius_km.is_finite());
        assert!(dirty.atmosphere_top_radius_km > dirty.planet_radius_km);
        assert!(dirty.mie_anisotropy_g <= 0.99);
        assert!(dirty.sky_exposure > 0.0);
    }

    #[test]
    fn dirty_flag_cache_tracks_static_and_dynamic_changes() {
        let mut cache = AtmosphereCacheState::default();
        let mut cfg = AtmosphereConfig {
            enabled: true,
            ..Default::default()
        };
        let cam = [0.0, 2.0, 5.0];
        let sun_dir = [0.3, 0.85, 0.4];
        let sun_col = [1.0, 0.97, 0.92];
        let inv_vp = glam::Mat4::IDENTITY;

        // First evaluation: both static and dynamic dirty.
        let (s0, d0) = cache.evaluate(&cfg, cam, sun_dir, sun_col, 2.5, inv_vp);
        assert!(s0 && d0);
        cache.mark_dispatched(&cfg, cam, sun_dir, sun_col, 2.5, inv_vp);

        // Unchanged frame: 0 dispatches needed.
        let (s1, d1) = cache.evaluate(&cfg, cam, sun_dir, sun_col, 2.5, inv_vp);
        assert!(!s1 && !d1);

        // Sun direction change: dynamic only, static stays clean!
        let sunset_dir = [0.98, 0.05, 0.1];
        let (s2, d2) = cache.evaluate(&cfg, cam, sunset_dir, sun_col, 2.5, inv_vp);
        assert!(!s2 && d2);
        cache.mark_dispatched(&cfg, cam, sunset_dir, sun_col, 2.5, inv_vp);

        // Medium parameter change: both static and dynamic dirty!
        cfg.mie_scattering_km *= 2.0;
        let (s3, d3) = cache.evaluate(&cfg, cam, sunset_dir, sun_col, 2.5, inv_vp);
        assert!(s3 && d3);
    }

    #[test]
    fn physical_ibl_shifts_from_noon_to_sunset_to_night() {
        let cfg = AtmosphereConfig {
            enabled: true,
            ..Default::default()
        };
        let (noon_sky, noon_gnd) = cfg.sample_sky_ground_ibl([0.2, 0.9, 0.3], [1.0; 3], 2.5);
        let (sunset_sky, _) = cfg.sample_sky_ground_ibl([0.99, 0.04, 0.1], [1.0; 3], 2.5);
        let (night_sky, night_gnd) = cfg.sample_sky_ground_ibl([0.2, -0.35, 0.3], [1.0; 3], 2.5);

        assert!(noon_sky[2] > noon_sky[0], "noon sky must be blue-dominant");
        assert!(
            noon_sky[2] > sunset_sky[2],
            "noon sky must be brighter in blue than sunset"
        );
        assert!(
            night_sky[2] < noon_sky[2] * 0.25,
            "night sky must be much dimmer than noon"
        );
        assert!(night_gnd[1] < noon_gnd[1] * 0.25);
    }

    #[test]
    fn weather_shader_state_sanitizes_and_derives_legacy_puddles() {
        let w = WeatherShaderState::default();
        assert_eq!(w.wetness, 0.0);
        assert_eq!(w.snow_height_min, -1.0e5);
        assert_eq!(w.wind_direction, [1.0, 0.0]);
        assert_eq!(w.ripple_scale, 1.0);

        let legacy = WeatherShaderState::from_legacy_params(1.5, 0.85, 0.2, 1.1);
        assert!((legacy.time_sec - 1.5).abs() < 1e-6);
        assert!((legacy.wetness - 0.85).abs() < 1e-6);
        assert!(legacy.puddle_coverage > 0.7);
        assert!((legacy.snow_accumulation - 0.2).abs() < 1e-6);
        assert!((legacy.wind_strength - 1.1).abs() < 1e-6);

        let norm = WeatherShaderState {
            wind_direction: [3.0, 4.0],
            ..Default::default()
        }
        .sanitized();
        assert!((norm.wind_direction[0] - 0.6).abs() < 1e-5);
        assert!((norm.wind_direction[1] - 0.8).abs() < 1e-5);
    }
}
