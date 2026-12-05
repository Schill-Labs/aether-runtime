//! Spatial acoustics: HRTF binaural ITD/ILD spatializer, Schroeder 4-comb + 2-allpass reverb
//! zones, occlusion world, multi-bus AudioMixer with voice-over ducking, and 4:1 IMA-ADPCM codec.

use crate::physics::PhysicsWorld;
use crate::physics_ext::{ConvexHullCollider, TriMeshCollider};
use glam::Vec3;
use std::collections::HashMap;

// ============================================================================
// 1. HrtfSpatializer (ITD Fractional Delay + ILD Head-Shadow One-Pole Low-Pass)
// ============================================================================

#[derive(Clone, Debug)]
pub struct HrtfSpatializer {
    pub sample_rate: f32,
    /// Inter-aural time delay max (~0.7 ms for human head width).
    pub max_itd_sec: f32,
}

impl Default for HrtfSpatializer {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl HrtfSpatializer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            max_itd_sec: 0.0007,
        }
    }

    /// Spatialize mono PCM to interleaved stereo `[L, R, L, R, ...]` given azimuth in `[-1, 1]`
    /// (`-1` = hard left, `0` = center, `+1` = hard right) and distance attenuation.
    pub fn spatialize_mono_to_stereo(
        &self,
        mono: &[f32],
        pan_azimuth: f32,
        distance: f32,
    ) -> Vec<f32> {
        let pan = pan_azimuth.clamp(-1.0, 1.0);
        let dist_atten = 1.0 / (1.0 + 0.12 * distance.max(0.0) * distance.max(0.0));

        // ITD fractional sample delay
        let max_delay_samples = self.max_itd_sec * self.sample_rate;
        let delay_l = if pan > 0.0 { pan * max_delay_samples } else { 0.0 };
        let delay_r = if pan < 0.0 { (-pan) * max_delay_samples } else { 0.0 };

        // ILD gain + head-shadow low-pass alpha (far ear is attenuated & muffled)
        let gain_l = (1.0 - 0.55 * pan.max(0.0)) * dist_atten;
        let gain_r = (1.0 - 0.55 * (-pan).max(0.0)) * dist_atten;
        let lp_l = (1.0 - 0.65 * pan.max(0.0)).clamp(0.15, 1.0);
        let lp_r = (1.0 - 0.65 * (-pan).max(0.0)).clamp(0.15, 1.0);

        let mut out = Vec::with_capacity(mono.len() * 2);
        let mut prev_l = 0.0f32;
        let mut prev_r = 0.0f32;

        let sample_delayed = |i: usize, delay: f32| -> f32 {
            let pos = i as f32 - delay;
            if pos < 0.0 {
                return 0.0;
            }
            let idx = pos.floor() as usize;
            let frac = pos - idx as f32;
            let s0 = mono.get(idx).copied().unwrap_or(0.0);
            let s1 = mono.get(idx + 1).copied().unwrap_or(s0);
            s0 + (s1 - s0) * frac
        };

        for i in 0..mono.len() {
            let raw_l = sample_delayed(i, delay_l) * gain_l;
            let raw_r = sample_delayed(i, delay_r) * gain_r;
            prev_l += lp_l * (raw_l - prev_l);
            prev_r += lp_r * (raw_r - prev_r);
            out.push(prev_l);
            out.push(prev_r);
        }
        out
    }
}

// ============================================================================
// 2. ReverbZone (Schroeder 4-Comb + 2-Allpass) & AcousticWorld
// ============================================================================

#[derive(Clone, Debug)]
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let out = self.buf[self.idx];
        self.buf[self.idx] = input + out * self.feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        out
    }
}

#[derive(Clone, Debug)]
struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
    gain: f32,
}

impl AllpassFilter {
    fn new(delay_samples: usize, gain: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            gain,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let v = input + delayed * self.gain;
        self.buf[self.idx] = v;
        self.idx = (self.idx + 1) % self.buf.len();
        delayed - v * self.gain
    }
}

#[derive(Clone, Debug)]
pub struct ReverbZone {
    pub center: Vec3,
    pub radius: f32,
    pub wet_mix: f32,
    combs: [CombFilter; 4],
    allpasses: [AllpassFilter; 2],
}

impl ReverbZone {
    pub fn new(center: Vec3, radius: f32, decay: f32, wet_mix: f32) -> Self {
        let fb = decay.clamp(0.2, 0.92);
        Self {
            center,
            radius: radius.max(0.5),
            wet_mix: wet_mix.clamp(0.0, 1.0),
            combs: [
                CombFilter::new(1116, fb),
                CombFilter::new(1188, fb * 0.98),
                CombFilter::new(1277, fb * 0.96),
                CombFilter::new(1356, fb * 0.94),
            ],
            allpasses: [AllpassFilter::new(225, 0.5), AllpassFilter::new(556, 0.5)],
        }
    }

    pub fn process_mono(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(input.len());
        for &x in input {
            let mut sum = 0.0f32;
            for comb in &mut self.combs {
                sum += comb.process(x);
            }
            let mut wet = sum * 0.25;
            for ap in &mut self.allpasses {
                wet = ap.process(wet);
            }
            out.push(x * (1.0 - self.wet_mix) + wet * self.wet_mix);
        }
        out
    }

    pub fn update_params(&mut self, decay: f32, wet_mix: f32) {
        let fb = decay.clamp(0.2, 0.92);
        self.wet_mix = wet_mix.clamp(0.0, 1.0);
        let scales = [1.0f32, 0.98, 0.96, 0.94];
        for (comb, scale) in self.combs.iter_mut().zip(scales) {
            comb.feedback = fb * scale;
        }
    }
}

pub const DEFAULT_ACOUSTIC_ABSORPTION: f32 = 0.25;

#[inline]
fn sanitize_absorption(absorption: f32) -> f32 {
    if absorption.is_finite() {
        absorption.clamp(0.0, 1.0)
    } else {
        DEFAULT_ACOUSTIC_ABSORPTION
    }
}

#[inline]
fn orient_acoustic_normal(raw_normal: Vec3, ray_dir: Vec3) -> Vec3 {
    let mut n = raw_normal.normalize_or_zero();
    if !n.is_finite() || n.length_squared() < 0.5 {
        -ray_dir
    } else {
        if n.dot(ray_dir) > 0.0 {
            n = -n;
        }
        n
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcousticHit {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub absorption: f32,
}

pub trait AcousticRaycaster {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit>;
}

impl<F> AcousticRaycaster for F
where
    F: Fn(Vec3, Vec3, f32) -> Option<AcousticHit>,
{
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        self(origin, direction, max_distance)
    }
}

impl AcousticRaycaster for TriMeshCollider {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let hit = self.raycast(origin, dir, max_distance)?;
        if !(hit.distance > 1.0e-6 && hit.distance <= max_distance) {
            return None;
        }
        Some(AcousticHit {
            distance: hit.distance,
            point: hit.point,
            normal: orient_acoustic_normal(hit.normal, dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

impl AcousticRaycaster for ConvexHullCollider {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let (dist, raw_normal) = self.raycast(origin, dir, max_distance)?;
        if !(dist > 1.0e-6 && dist <= max_distance) {
            return None;
        }
        Some(AcousticHit {
            distance: dist,
            point: origin + dir * dist,
            normal: orient_acoustic_normal(raw_normal, dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

impl AcousticRaycaster for PhysicsWorld {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let hit = self.raycast_filtered(
            origin.to_array(),
            dir.to_array(),
            max_distance,
            1.0e-6,
            true,
        )?;
        Some(AcousticHit {
            distance: hit.distance,
            point: Vec3::from_array(hit.point),
            normal: orient_acoustic_normal(Vec3::from_array(hit.normal), dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

/// Configurable [`AcousticRaycaster`] adapter combining a [`PhysicsWorld`] and optional extra
/// [`TriMeshCollider`] surfaces with per-body / per-mesh surface absorption and trigger filtering.
#[derive(Clone, Debug)]
pub struct PhysicsAcousticRaycaster<'a> {
    pub physics: Option<&'a PhysicsWorld>,
    pub extra_trimeshes: Vec<(&'a TriMeshCollider, f32)>,
    pub body_absorptions: HashMap<u32, f32>,
    pub default_absorption: f32,
    pub ignore_triggers: bool,
}

impl<'a> Default for PhysicsAcousticRaycaster<'a> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> PhysicsAcousticRaycaster<'a> {
    pub fn new() -> Self {
        Self {
            physics: None,
            extra_trimeshes: Vec::new(),
            body_absorptions: HashMap::new(),
            default_absorption: DEFAULT_ACOUSTIC_ABSORPTION,
            ignore_triggers: true,
        }
    }

    pub fn from_physics(physics: &'a PhysicsWorld) -> Self {
        Self {
            physics: Some(physics),
            ..Self::new()
        }
    }

    pub fn from_trimesh(mesh: &'a TriMeshCollider, absorption: f32) -> Self {
        let mut out = Self::new();
        out.add_trimesh(mesh, absorption);
        out
    }

    pub fn with_default_absorption(mut self, absorption: f32) -> Self {
        self.default_absorption = sanitize_absorption(absorption);
        self
    }

    pub fn with_body_absorption(mut self, body_id: u32, absorption: f32) -> Self {
        self.body_absorptions
            .insert(body_id, sanitize_absorption(absorption));
        self
    }

    pub fn set_body_absorption(&mut self, body_id: u32, absorption: f32) {
        self.body_absorptions
            .insert(body_id, sanitize_absorption(absorption));
    }

    pub fn add_trimesh(&mut self, mesh: &'a TriMeshCollider, absorption: f32) {
        self.extra_trimeshes
            .push((mesh, sanitize_absorption(absorption)));
    }

    pub fn with_ignore_triggers(mut self, ignore_triggers: bool) -> Self {
        self.ignore_triggers = ignore_triggers;
        self
    }
}

impl<'a> AcousticRaycaster for PhysicsAcousticRaycaster<'a> {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }

        let mut best_t = max_distance;
        let mut best: Option<AcousticHit> = None;

        if let Some(world) = self.physics {
            if let Some(hit) = world.raycast_filtered(
                origin.to_array(),
                dir.to_array(),
                best_t,
                1.0e-6,
                self.ignore_triggers,
            ) {
                if hit.distance > 1.0e-6 && hit.distance <= best_t {
                    best_t = hit.distance;
                    let abs = self
                        .body_absorptions
                        .get(&hit.body_id)
                        .copied()
                        .unwrap_or(self.default_absorption);
                    best = Some(AcousticHit {
                        distance: hit.distance,
                        point: Vec3::from_array(hit.point),
                        normal: orient_acoustic_normal(Vec3::from_array(hit.normal), dir),
                        absorption: sanitize_absorption(abs),
                    });
                }
            }
        }

        for &(mesh, absorption) in &self.extra_trimeshes {
            if let Some(hit) = mesh.raycast(origin, dir, best_t) {
                if hit.distance > 1.0e-6 && hit.distance <= best_t {
                    best_t = hit.distance;
                    best = Some(AcousticHit {
                        distance: hit.distance,
                        point: hit.point,
                        normal: orient_acoustic_normal(hit.normal, dir),
                        absorption: sanitize_absorption(absorption),
                    });
                }
            }
        }

        best
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DirectivityPattern {
    #[default]
    Omnidirectional,
    Cardioid {
        sharpness: f32,
    },
    Cone {
        inner_cos: f32,
        outer_cos: f32,
        outer_gain: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarlyReflectionTap {
    pub delay_samples: usize,
    pub gain: f32,
    pub lowpass: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AcousticTraceResult {
    pub distance: f32,
    pub occlusion: f32,
    pub directivity_gain: f32,
    pub air_lowpass: f32,
    pub early_taps: Vec<EarlyReflectionTap>,
    pub estimated_rt60: f32,
    pub estimated_wet_mix: f32,
    pub enclosure_ratio: f32,
}

#[derive(Clone, Debug)]
pub struct AcousticWorld {
    pub zones: Vec<ReverbZone>,
    pub air_absorption_per_meter: f32,
    pub occlusion_rays: usize,
    pub reflection_rays: usize,
    pub max_reflection_dist: f32,
    pub dynamic_reverb: Option<ReverbZone>,
    early_delay_ring: Vec<f32>,
    early_delay_write: usize,
    early_tap_lp: [f32; 12],
}

impl Default for AcousticWorld {
    fn default() -> Self {
        Self {
            zones: Vec::new(),
            air_absorption_per_meter: 0.015,
            occlusion_rays: 5,
            reflection_rays: 14,
            max_reflection_dist: 60.0,
            dynamic_reverb: None,
            early_delay_ring: Vec::new(),
            early_delay_write: 0,
            early_tap_lp: [0.0; 12],
        }
    }
}

impl AcousticWorld {
    pub fn add_zone(&mut self, zone: ReverbZone) {
        self.zones.push(zone);
    }

    /// Process audio with occlusion factor (`0.0` = clear, `1.0` = fully occluded) and active reverb zone.
    pub fn process_source(
        &mut self,
        source_pos: Vec3,
        occlusion: f32,
        mono: &[f32],
    ) -> Vec<f32> {
        let occ_gain = 1.0 - occlusion.clamp(0.0, 0.92);
        let mut dry: Vec<f32> = mono.iter().map(|&s| s * occ_gain).collect();
        for zone in &mut self.zones {
            if (source_pos - zone.center).length() <= zone.radius {
                dry = zone.process_mono(&dry);
                break;
            }
        }
        dry
    }

    pub fn compute_directivity_gain(
        source_forward: Option<Vec3>,
        to_listener: Vec3,
        pattern: DirectivityPattern,
    ) -> f32 {
        let Some(fwd) = source_forward else {
            return 1.0;
        };
        let fwd_dir = fwd.try_normalize().unwrap_or(Vec3::ZERO);
        let listen_dir = to_listener.try_normalize().unwrap_or(Vec3::ZERO);
        if fwd_dir.length_squared() < 1e-6 || listen_dir.length_squared() < 1e-6 {
            return 1.0;
        }
        let cos_theta = fwd_dir.dot(listen_dir).clamp(-1.0, 1.0);
        match pattern {
            DirectivityPattern::Omnidirectional => 1.0,
            DirectivityPattern::Cardioid { sharpness } => {
                (0.5 + 0.5 * cos_theta)
                    .clamp(0.0, 1.0)
                    .powf(sharpness.max(0.1))
            }
            DirectivityPattern::Cone {
                inner_cos,
                outer_cos,
                outer_gain,
            } => {
                let ic = inner_cos.clamp(-1.0, 1.0);
                let oc = outer_cos.clamp(-1.0, ic);
                let og = outer_gain.clamp(0.0, 1.0);
                if cos_theta >= ic {
                    1.0
                } else if cos_theta <= oc {
                    og
                } else {
                    let t = ((cos_theta - oc) / (ic - oc).max(1e-5)).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    og + (1.0 - og) * smooth
                }
            }
        }
    }

    /// Multi-ray soft occlusion trace between `source_pos` and `listener_pos` in `[0.0, 1.0]`.
    pub fn trace_occlusion(
        &self,
        raycaster: &dyn AcousticRaycaster,
        source_pos: Vec3,
        listener_pos: Vec3,
    ) -> f32 {
        let delta = listener_pos - source_pos;
        let dist = delta.length();
        if dist < 1e-3 {
            return 0.0;
        }
        let dir = delta / dist;
        let ray_dist = (dist - 1e-3).max(1e-4);
        let up = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let u = dir.cross(up).normalize();
        let v = dir.cross(u).normalize();

        let total_rays = self.occlusion_rays.max(1);
        let mut occluded_sum = 0.0f32;

        if let Some(hit) = raycaster.cast_ray(source_pos, dir, ray_dist) {
            occluded_sum += 0.6 + 0.4 * hit.absorption.clamp(0.0, 1.0);
        }

        let ring_rays = total_rays - 1;
        let ring_radius = 0.25f32;
        for i in 0..ring_rays {
            let angle = (i as f32 / ring_rays as f32) * std::f32::consts::TAU;
            let offset = (u * angle.cos() + v * angle.sin()) * ring_radius;
            if let Some(hit) = raycaster.cast_ray(source_pos + offset, dir, ray_dist) {
                occluded_sum += 0.6 + 0.4 * hit.absorption.clamp(0.0, 1.0);
            }
        }

        (occluded_sum / total_rays as f32).clamp(0.0, 1.0)
    }

    /// Trace full acoustic environment: multi-ray occlusion, source directivity, air absorption,
    /// early reflection taps, and Sabine/Eyring enclosure RT60 estimate.
    pub fn trace_acoustics(
        &self,
        raycaster: &dyn AcousticRaycaster,
        source_pos: Vec3,
        listener_pos: Vec3,
        source_forward: Option<Vec3>,
        directivity: DirectivityPattern,
        sample_rate: f32,
    ) -> AcousticTraceResult {
        let to_listener = listener_pos - source_pos;
        let distance = to_listener.length();
        let occlusion = self.trace_occlusion(raycaster, source_pos, listener_pos);
        let directivity_gain =
            Self::compute_directivity_gain(source_forward, to_listener, directivity);
        let air_lowpass = (-self.air_absorption_per_meter.max(0.0)
            * distance
            * (1.0 + occlusion * 2.0))
            .exp()
            .clamp(0.08, 1.0);

        let n_refl = self.reflection_rays.max(6);
        let max_dist = self.max_reflection_dist.max(1.0);
        let sr = sample_rate.max(8_000.0);

        let mut hit_count = 0usize;
        let mut sum_dist = 0.0f32;
        let mut sum_abs = 0.0f32;
        let mut early_taps = Vec::with_capacity(n_refl);

        let dirs = deterministic_sphere_dirs(n_refl);
        for d in dirs {
            let Some(hit) = raycaster.cast_ray(listener_pos, d, max_dist) else {
                continue;
            };
            hit_count += 1;
            sum_dist += hit.distance.max(0.1);
            let abs = hit.absorption.clamp(0.02, 0.98);
            sum_abs += abs;

            // Check shadow ray from hit point back toward source for valid 1st-order reflection.
            let surf_origin = hit.point + hit.normal.normalize_or_zero() * 0.02;
            let to_src = source_pos - surf_origin;
            let bounce_src_dist = to_src.length();
            let path_blocked = if bounce_src_dist > 0.05 {
                let dir_to_src = to_src / bounce_src_dist;
                raycaster
                    .cast_ray(surf_origin, dir_to_src, (bounce_src_dist - 0.03).max(0.01))
                    .is_some()
            } else {
                false
            };

            if !path_blocked {
                let total_path = hit.distance + (hit.point - source_pos).length();
                let extra_dist = (total_path - distance).max(0.0);
                let delay_samples = ((extra_dist / 343.0) * sr).round() as usize;
                let gain = ((1.0 - abs).clamp(0.05, 0.95) / (1.0 + 0.08 * total_path))
                    * directivity_gain.max(0.25);
                let lowpass = (-self.air_absorption_per_meter.max(0.0) * total_path)
                    .exp()
                    .clamp(0.1, 1.0);
                early_taps.push(EarlyReflectionTap {
                    delay_samples,
                    gain,
                    lowpass,
                });
            }
        }

        early_taps.sort_by_key(|t| t.delay_samples);
        if early_taps.len() > 12 {
            early_taps.truncate(12);
        }

        let enclosure_ratio = (hit_count as f32 / n_refl as f32).clamp(0.0, 1.0);
        let (estimated_rt60, estimated_wet_mix) = if hit_count > 0 {
            let mean_free_path = (sum_dist / hit_count as f32).max(1.0);
            let mean_abs = (sum_abs / hit_count as f32).clamp(0.03, 0.98);
            let eyring_denom = (-(1.0 - mean_abs).ln()).max(0.05);
            let rt60 = ((0.161 * mean_free_path / eyring_denom) * enclosure_ratio).clamp(0.08, 4.5);
            let wet = (enclosure_ratio * (0.15 + 0.45 * (1.0 - mean_abs))).clamp(0.0, 0.75);
            (rt60, wet)
        } else {
            (0.0, 0.0)
        };

        AcousticTraceResult {
            distance,
            occlusion,
            directivity_gain,
            air_lowpass,
            early_taps,
            estimated_rt60,
            estimated_wet_mix,
            enclosure_ratio,
        }
    }

    /// Process mono source through ray-traced occlusion, directivity, air-absorption low-pass,
    /// early reflection delay taps (backed by a persistent 48,000-sample ring buffer so taps
    /// longer than the caller's chunk size carry across streaming calls), and static/dynamic
    /// Schroeder late reverb.
    #[allow(clippy::too_many_arguments)]
    pub fn process_source_traced(
        &mut self,
        raycaster: &dyn AcousticRaycaster,
        source_pos: Vec3,
        listener_pos: Vec3,
        source_forward: Option<Vec3>,
        directivity: DirectivityPattern,
        sample_rate: f32,
        mono: &[f32],
    ) -> Vec<f32> {
        const MAX_EARLY_DELAY_SAMPLES: usize = 48_000;
        let trace = self.trace_acoustics(
            raycaster,
            source_pos,
            listener_pos,
            source_forward,
            directivity,
            sample_rate,
        );
        let direct_gain = (1.0 - trace.occlusion.clamp(0.0, 0.92)) * trace.directivity_gain;
        let alpha = trace.air_lowpass;

        let mut out = vec![0.0f32; mono.len()];
        let mut lp_direct = 0.0f32;
        for (i, &s) in mono.iter().enumerate() {
            let raw = s * direct_gain;
            lp_direct += alpha * (raw - lp_direct);
            out[i] = lp_direct;
        }

        if !mono.is_empty() {
            if self.early_delay_ring.len() < MAX_EARLY_DELAY_SAMPLES {
                self.early_delay_ring.resize(MAX_EARLY_DELAY_SAMPLES, 0.0);
                self.early_delay_write = 0;
            }
            let ring_len = self.early_delay_ring.len();
            let tap_count = trace.early_taps.len().min(self.early_tap_lp.len());
            let tap_norm = if tap_count > 0 {
                (1.0 / (trace.early_taps.len() as f32).sqrt()).min(0.65)
            } else {
                0.0
            };

            for (i, &s) in mono.iter().enumerate() {
                self.early_delay_ring[self.early_delay_write] = s;
                for (t_idx, tap) in trace.early_taps.iter().take(tap_count).enumerate() {
                    if tap.delay_samples < ring_len {
                        let read_idx =
                            (self.early_delay_write + ring_len - tap.delay_samples) % ring_len;
                        let src_s = self.early_delay_ring[read_idx] * tap.gain * tap_norm;
                        let lp = &mut self.early_tap_lp[t_idx];
                        *lp += tap.lowpass * (src_s - *lp);
                        out[i] += *lp;
                    }
                }
                self.early_delay_write = (self.early_delay_write + 1) % ring_len;
            }
        }

        let mut used_static_zone = false;
        for zone in &mut self.zones {
            if (source_pos - zone.center).length() <= zone.radius
                || (listener_pos - zone.center).length() <= zone.radius
            {
                out = zone.process_mono(&out);
                used_static_zone = true;
                break;
            }
        }

        if !used_static_zone && trace.estimated_wet_mix > 0.01 {
            let decay = (0.25 + 0.65 * (trace.estimated_rt60 / 3.0).clamp(0.0, 1.0)).clamp(0.2, 0.92);
            let wet = trace.estimated_wet_mix;
            let dyn_zone = self
                .dynamic_reverb
                .get_or_insert_with(|| ReverbZone::new(listener_pos, 100.0, decay, wet));
            dyn_zone.update_params(decay, wet);
            out = dyn_zone.process_mono(&out);
        }

        out
    }

    /// Full ray-traced acoustics + HRTF binaural stereo spatialization.
    #[allow(clippy::too_many_arguments)]
    pub fn process_source_spatialized(
        &mut self,
        hrtf: &HrtfSpatializer,
        raycaster: &dyn AcousticRaycaster,
        source_pos: Vec3,
        listener_pos: Vec3,
        listener_right: Vec3,
        source_forward: Option<Vec3>,
        directivity: DirectivityPattern,
        mono: &[f32],
    ) -> Vec<f32> {
        let traced_mono = self.process_source_traced(
            raycaster,
            source_pos,
            listener_pos,
            source_forward,
            directivity,
            hrtf.sample_rate,
            mono,
        );
        let to_src = source_pos - listener_pos;
        let dist = to_src.length();
        let pan = to_src
            .try_normalize()
            .unwrap_or(Vec3::ZERO)
            .dot(listener_right.try_normalize().unwrap_or(Vec3::X))
            .clamp(-1.0, 1.0);
        hrtf.spatialize_mono_to_stereo(&traced_mono, pan, dist)
    }
}

fn deterministic_sphere_dirs(count: usize) -> Vec<Vec3> {
    if count == 14 {
        let diag = 1.0 / 3.0f32.sqrt();
        return vec![
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(diag, diag, diag),
            Vec3::new(-diag, diag, diag),
            Vec3::new(diag, -diag, diag),
            Vec3::new(-diag, -diag, diag),
            Vec3::new(diag, diag, -diag),
            Vec3::new(-diag, diag, -diag),
            Vec3::new(diag, -diag, -diag),
            Vec3::new(-diag, -diag, -diag),
        ];
    }
    let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
    (0..count)
        .map(|i| {
            let y = 1.0 - (i as f32 / (count.saturating_sub(1).max(1) as f32)) * 2.0;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let theta = golden * i as f32;
            Vec3::new(theta.cos() * r, y, theta.sin() * r).normalize()
        })
        .collect()
}

// ============================================================================
// 3. AudioMixer (Master / Sfx / Voice / Music / Ui + Voice-Over Ducking)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerBus {
    Master = 0,
    Sfx = 1,
    Voice = 2,
    Music = 3,
    Ui = 4,
}

#[derive(Clone, Debug)]
pub struct AudioMixer {
    pub bus_gains: [f32; 5],
    pub duck_threshold: f32,
    pub duck_attenuation: f32,
    pub current_duck: f32,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioMixer {
    pub fn new() -> Self {
        Self {
            bus_gains: [1.0; 5],
            duck_threshold: 0.05,
            duck_attenuation: 0.35,
            current_duck: 1.0,
        }
    }

    pub fn set_bus_gain(&mut self, bus: MixerBus, gain: f32) {
        self.bus_gains[bus as usize] = gain.clamp(0.0, 2.0);
    }

    /// Mix per-bus mono stems into a single master buffer, automatically ducking Music & SFX
    /// when Voice RMS energy exceeds `duck_threshold`.
    pub fn mix_frame(
        &mut self,
        sfx: &[f32],
        voice: &[f32],
        music: &[f32],
        ui: &[f32],
    ) -> Vec<f32> {
        let len = sfx.len().max(voice.len()).max(music.len()).max(ui.len());
        let voice_rms = if voice.is_empty() {
            0.0
        } else {
            (voice.iter().map(|&v| v * v).sum::<f32>() / voice.len() as f32).sqrt()
        };
        let target_duck = if voice_rms > self.duck_threshold {
            self.duck_attenuation
        } else {
            1.0
        };
        self.current_duck += (target_duck - self.current_duck) * 0.5;

        let g_master = self.bus_gains[MixerBus::Master as usize];
        let g_sfx = self.bus_gains[MixerBus::Sfx as usize] * self.current_duck;
        let g_voice = self.bus_gains[MixerBus::Voice as usize];
        let g_music = self.bus_gains[MixerBus::Music as usize] * self.current_duck;
        let g_ui = self.bus_gains[MixerBus::Ui as usize];

        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let s = sfx.get(i).copied().unwrap_or(0.0) * g_sfx
                + voice.get(i).copied().unwrap_or(0.0) * g_voice
                + music.get(i).copied().unwrap_or(0.0) * g_music
                + ui.get(i).copied().unwrap_or(0.0) * g_ui;
            out.push((s * g_master).clamp(-1.0, 1.0));
        }
        out
    }
}

// ============================================================================
// 4. IMA-ADPCM 4:1 Streaming Audio Codec
// ============================================================================

pub(crate) const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
pub(crate) const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// Encode 16-bit PCM into 4-bit IMA-ADPCM (4:1 compression ratio).
pub fn encode_ima_adpcm(pcm: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm.len().div_ceil(2));
    let mut predictor: i32 = 0;
    let mut step_idx: i32 = 0;
    let mut low_nibble: Option<u8> = None;

    for &sample in pcm {
        let mut diff = sample as i32 - predictor;
        let mut nibble: u8 = 0;
        if diff < 0 {
            nibble = 8;
            diff = -diff;
        }
        let step = IMA_STEP_TABLE[step_idx as usize];
        let mut vpdiff = step >> 3;
        if diff >= step {
            nibble |= 4;
            diff -= step;
            vpdiff += step;
        }
        let step2 = step >> 1;
        if diff >= step2 {
            nibble |= 2;
            diff -= step2;
            vpdiff += step2;
        }
        let step4 = step >> 2;
        if diff >= step4 {
            nibble |= 1;
            vpdiff += step4;
        }

        if (nibble & 8) != 0 {
            predictor -= vpdiff;
        } else {
            predictor += vpdiff;
        }
        predictor = predictor.clamp(-32768, 32767);
        step_idx = (step_idx + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);

        if let Some(lo) = low_nibble.take() {
            out.push(lo | (nibble << 4));
        } else {
            low_nibble = Some(nibble);
        }
    }
    if let Some(lo) = low_nibble {
        out.push(lo);
    }
    out
}

/// Decode 4-bit IMA-ADPCM back to 16-bit PCM.
pub fn decode_ima_adpcm(data: &[u8], sample_count: usize) -> Vec<i16> {
    let mut out = Vec::with_capacity(sample_count);
    let mut predictor: i32 = 0;
    let mut step_idx: i32 = 0;

    for i in 0..sample_count {
        let byte = data.get(i / 2).copied().unwrap_or(0);
        let nibble = if i % 2 == 0 { byte & 0x0F } else { (byte >> 4) & 0x0F };
        let step = IMA_STEP_TABLE[step_idx as usize];
        let mut vpdiff = step >> 3;
        if (nibble & 4) != 0 {
            vpdiff += step;
        }
        if (nibble & 2) != 0 {
            vpdiff += step >> 1;
        }
        if (nibble & 1) != 0 {
            vpdiff += step >> 2;
        }
        if (nibble & 8) != 0 {
            predictor -= vpdiff;
        } else {
            predictor += vpdiff;
        }
        predictor = predictor.clamp(-32768, 32767);
        step_idx = (step_idx + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);
        out.push(predictor as i16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hrtf_spatializer_applies_itd_and_ild() {
        let hrtf = HrtfSpatializer::new(48_000.0);
        let mut impulse = vec![0.0f32; 128];
        impulse[10] = 1.0;
        let stereo = hrtf.spatialize_mono_to_stereo(&impulse, 1.0, 0.5);
        assert_eq!(stereo.len(), 256);
        let energy_l: f32 = stereo.iter().step_by(2).map(|x| x * x).sum();
        let energy_r: f32 = stereo.iter().skip(1).step_by(2).map(|x| x * x).sum();
        assert!(energy_r > energy_l * 2.0, "hard-right source should be louder in right ear");
    }

    #[test]
    fn reverb_zone_and_acoustic_world_tail_and_occlusion() {
        let mut world = AcousticWorld::default();
        world.add_zone(ReverbZone::new(Vec3::ZERO, 10.0, 0.75, 0.6));
        let mut sig = vec![0.0f32; 4096];
        sig[0] = 1.0;
        let wet = world.process_source(Vec3::new(1.0, 0.0, 0.0), 0.0, &sig);
        let tail_energy: f32 = wet[1000..].iter().map(|x| x * x).sum();
        assert!(tail_energy > 0.01, "reverb tail should carry energy");

        let mut world2 = AcousticWorld::default();
        let occluded = world2.process_source(Vec3::ZERO, 0.8, &[1.0; 16]);
        assert!(occluded[0] < 0.25);
    }

    #[test]
    fn audio_mixer_ducks_music_during_voice_over() {
        let mut mixer = AudioMixer::new();
        let music = vec![0.6f32; 64];
        let silent = vec![0.0f32; 64];
        let loud_voice = vec![0.4f32; 64];

        let no_vo = mixer.mix_frame(&silent, &silent, &music, &silent);
        assert!((no_vo[0] - 0.6).abs() < 1e-3);

        for _ in 0..8 {
            let _ = mixer.mix_frame(&silent, &loud_voice, &music, &silent);
        }
        assert!(mixer.current_duck < 0.45, "music should be ducked while voice is active");
    }

    #[test]
    fn ima_adpcm_round_trip_4_to_1_compression() {
        let mut pcm = Vec::with_capacity(512);
        for i in 0..512 {
            let t = i as f32 * 0.08;
            pcm.push((t.sin() * 14_000.0) as i16);
        }
        let encoded = encode_ima_adpcm(&pcm);
        assert_eq!(encoded.len(), 256); // 512 * 2 bytes -> 256 bytes = 4:1
        let decoded = decode_ima_adpcm(&encoded, pcm.len());
        assert_eq!(decoded.len(), pcm.len());
        let avg_err: f32 = pcm
            .iter()
            .zip(decoded.iter())
            .map(|(&a, &b)| (a as f32 - b as f32).abs())
            .sum::<f32>()
            / pcm.len() as f32;
        assert!(avg_err < 450.0, "ADPCM reconstruction error too high: {avg_err}");
    }

    #[test]
    fn multi_ray_occlusion_unobstructed_partial_and_full_wall() {
        let world = AcousticWorld::default();
        let src = Vec3::new(0.0, 0.0, -5.0);
        let listener = Vec3::new(0.0, 0.0, 5.0);

        let no_wall = |_orig: Vec3, _dir: Vec3, _max: f32| -> Option<AcousticHit> { None };
        assert_eq!(world.trace_occlusion(&no_wall, src, listener), 0.0);

        // Full wall at z = 0 spanning all x,y
        let full_wall = |orig: Vec3, dir: Vec3, max_d: f32| -> Option<AcousticHit> {
            if dir.z.abs() < 1e-5 {
                return None;
            }
            let t = -orig.z / dir.z;
            if t > 0.0 && t <= max_d {
                Some(AcousticHit {
                    distance: t,
                    point: orig + dir * t,
                    normal: Vec3::NEG_Z,
                    absorption: 0.9,
                })
            } else {
                None
            }
        };
        let occ_full = world.trace_occlusion(&full_wall, src, listener);
        assert!(occ_full > 0.9, "full wall occlusion={occ_full}");

        // Grazing half-wall at z = 0 only for x >= 0.05 (intersects only part of 0.25m ray bundle)
        let half_wall = |orig: Vec3, dir: Vec3, max_d: f32| -> Option<AcousticHit> {
            if dir.z.abs() < 1e-5 {
                return None;
            }
            let t = -orig.z / dir.z;
            if t > 0.0 && t <= max_d {
                let pt = orig + dir * t;
                if pt.x >= 0.05 {
                    return Some(AcousticHit {
                        distance: t,
                        point: pt,
                        normal: Vec3::NEG_Z,
                        absorption: 0.8,
                    });
                }
            }
            None
        };
        let occ_partial = world.trace_occlusion(&half_wall, src, listener);
        assert!(
            occ_partial > 0.05 && occ_partial < occ_full,
            "partial grazing occlusion should be strictly between 0 and full: {occ_partial}"
        );
    }

    #[test]
    fn directivity_patterns_and_air_absorption_over_distance() {
        let world = AcousticWorld::default();
        let no_wall = |_orig: Vec3, _dir: Vec3, _max: f32| -> Option<AcousticHit> { None };

        let fwd = Some(Vec3::Z);
        let front = world.trace_acoustics(
            &no_wall,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 4.0),
            fwd,
            DirectivityPattern::Cardioid { sharpness: 1.0 },
            48_000.0,
        );
        let side = world.trace_acoustics(
            &no_wall,
            Vec3::ZERO,
            Vec3::new(4.0, 0.0, 0.0),
            fwd,
            DirectivityPattern::Cardioid { sharpness: 1.0 },
            48_000.0,
        );
        let back = world.trace_acoustics(
            &no_wall,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -4.0),
            fwd,
            DirectivityPattern::Cardioid { sharpness: 1.0 },
            48_000.0,
        );
        assert!((front.directivity_gain - 1.0).abs() < 1e-4);
        assert!((side.directivity_gain - 0.5).abs() < 1e-4);
        assert!(back.directivity_gain < 1e-4);

        let cone = DirectivityPattern::Cone {
            inner_cos: 0.9,
            outer_cos: 0.5,
            outer_gain: 0.2,
        };
        assert!((AcousticWorld::compute_directivity_gain(fwd, Vec3::Z, cone) - 1.0).abs() < 1e-4);
        assert!(
            (AcousticWorld::compute_directivity_gain(fwd, Vec3::NEG_Z, cone) - 0.2).abs() < 1e-4
        );

        let near_trace = world.trace_acoustics(
            &no_wall,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
        );
        let far_trace = world.trace_acoustics(
            &no_wall,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 80.0),
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
        );
        assert!(
            far_trace.air_lowpass < near_trace.air_lowpass,
            "distant sound must have stronger air absorption low-pass"
        );
    }

    #[test]
    fn room_raytrace_early_reflections_schroeder_rt60_and_hrtf_spatialization() {
        // Enclosed 10m x 6m x 10m room centered at origin: x in [-5,5], y in [-3,3], z in [-5,5]
        let room_raycaster = |orig: Vec3, dir: Vec3, max_d: f32| -> Option<AcousticHit> {
            let bounds = [5.0f32, 3.0, 5.0];
            let mut best_t = f32::INFINITY;
            let mut best_n = Vec3::ZERO;
            for axis in 0..3 {
                let d = dir[axis];
                if d.abs() < 1e-6 {
                    continue;
                }
                for sign in [-1.0f32, 1.0] {
                    let plane = sign * bounds[axis];
                    let t = (plane - orig[axis]) / d;
                    if t > 1e-4 && t <= max_d && t < best_t {
                        best_t = t;
                        let mut n = Vec3::ZERO;
                        n[axis] = -sign;
                        best_n = n;
                    }
                }
            }
            if best_t.is_finite() {
                Some(AcousticHit {
                    distance: best_t,
                    point: orig + dir * best_t,
                    normal: best_n,
                    absorption: 0.2,
                })
            } else {
                None
            }
        };

        let mut world = AcousticWorld::default();
        let src = Vec3::new(2.0, 0.0, -1.0);
        let listener = Vec3::new(-1.0, 0.0, 0.0);
        let trace = world.trace_acoustics(
            &room_raycaster,
            src,
            listener,
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
        );
        assert!(trace.enclosure_ratio > 0.9, "closed room should hit all rays");
        assert!(trace.estimated_rt60 > 0.3, "reflective room should have RT60");
        assert!(!trace.early_taps.is_empty(), "room should produce early taps");
        assert!(trace.early_taps.iter().any(|t| t.delay_samples > 100 && t.gain > 0.01));

        let mut impulse = vec![0.0f32; 4096];
        impulse[0] = 1.0;
        let hrtf = HrtfSpatializer::new(48_000.0);
        let stereo = world.process_source_spatialized(
            &hrtf,
            &room_raycaster,
            src,
            listener,
            Vec3::X,
            None,
            DirectivityPattern::Omnidirectional,
            &impulse,
        );
        assert_eq!(stereo.len(), 8192);
        let left_e: f32 = stereo.iter().step_by(2).map(|v| v * v).sum();
        let right_e: f32 = stereo.iter().skip(1).step_by(2).map(|v| v * v).sum();
        let tail_e: f32 = stereo[2400..].iter().map(|v| v * v).sum();
        assert!(right_e > left_e * 1.5, "source to +X should pan right");
        assert!(tail_e > 1e-4, "dynamic Schroeder reverb tail should carry energy");
    }

    #[test]
    fn streaming_chunks_preserve_early_reflection_taps_beyond_chunk_len() {
        // Single wall behind source/listener producing a 1st-order reflection >200 samples.
        let single_wall = |orig: Vec3, dir: Vec3, max_d: f32| -> Option<AcousticHit> {
            if dir.x >= -1e-5 {
                return None;
            }
            let t = (-4.0 - orig.x) / dir.x;
            if t > 1e-4 && t <= max_d {
                Some(AcousticHit {
                    distance: t,
                    point: orig + dir * t,
                    normal: Vec3::X,
                    absorption: 0.1,
                })
            } else {
                None
            }
        };
        let mut world = AcousticWorld::default();
        let src = Vec3::ZERO;
        let listener = Vec3::ZERO;

        let mut impulse_chunk = vec![0.0f32; 64];
        impulse_chunk[0] = 1.0;
        let _ = world.process_source_traced(
            &single_wall,
            src,
            listener,
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
            &impulse_chunk,
        );

        let silent_chunk = vec![0.0f32; 64];
        let mut later_energy = 0.0f32;
        for _ in 0..32 {
            let chunk_out = world.process_source_traced(
                &single_wall,
                src,
                listener,
                None,
                DirectivityPattern::Omnidirectional,
                48_000.0,
                &silent_chunk,
            );
            later_energy += chunk_out.iter().map(|v| v * v).sum::<f32>();
        }
        assert!(
            later_energy > 1e-4,
            "early reflections beyond chunk length must arrive across subsequent streaming chunks"
        );
    }

    #[test]
    fn physics_and_trimesh_acoustic_raycaster_edge_cases_and_per_body_absorption() {
        use crate::physics::{Collider, RigidBody};

        // Wall TriMesh at z = 0 spanning x in [-4, 4], y in [0, 4]
        let wall_tris = vec![
            [
                Vec3::new(-4.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
            ],
            [
                Vec3::new(-4.0, 0.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
                Vec3::new(-4.0, 4.0, 0.0),
            ],
        ];
        let wall_mesh = TriMeshCollider::new(wall_tris);

        // Unnormalized dir, zero dir, NaN dir, max_distance <= 0
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::new(0.0, 0.0, -5.0), 4.0)
            .is_some());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::ZERO, 4.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::new(f32::NAN, 0.0, -1.0), 4.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::NEG_Z, 0.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::NEG_Z, -1.0)
            .is_none());

        // Grazing axis-aligned ray on TriMesh AABB boundary (y = 0, dir = -Z)
        let grazing_mesh_hit = wall_mesh
            .cast_ray(Vec3::new(0.0, 0.0, 2.0), Vec3::NEG_Z, 5.0)
            .expect("grazing ray on TriMesh AABB boundary must hit");
        assert!((grazing_mesh_hit.distance - 2.0).abs() < 1e-4);
        assert!(grazing_mesh_hit.normal.dot(Vec3::NEG_Z) <= 0.0);

        // PhysicsWorld with box, trigger, sphere, and convex hull
        let mut world = PhysicsWorld::default();
        let mut trigger = RigidBody::static_body(
            1,
            [0.0, 1.0, 1.0],
            Collider::Box {
                half_extents: [1.0, 1.0, 0.25],
            },
        );
        trigger.is_trigger = true;
        world.add_body(trigger);

        world.add_body(RigidBody::static_body(
            2,
            [0.0, 1.0, -1.0],
            Collider::Box {
                half_extents: [2.0, 1.0, 0.5],
            },
        ));
        world.add_body(RigidBody::static_body(
            3,
            [6.0, 1.0, 0.0],
            Collider::Sphere { radius: 1.0 },
        ));
        world.add_convex_hull(
            4,
            [-6.0, 1.0, 0.0],
            ConvexHullCollider::from_box(Vec3::ZERO, Vec3::ONE),
        );

        // PhysicsWorld::cast_ray ignores trigger (id 1) and hits solid box (id 2) at z = -0.5
        let hit = world
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("solid box behind trigger must be hit");
        assert!((hit.distance - 3.5).abs() < 1e-4);
        assert!((hit.normal - Vec3::Z).length() < 1e-4);
        assert!((hit.absorption - DEFAULT_ACOUSTIC_ABSORPTION).abs() < 1e-6);

        // Grazing axis-aligned ray along box AABB top face (y = 2.0, dir = -Z)
        let grazing_box_hit = world
            .cast_ray(Vec3::new(0.0, 2.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("grazing ray on Box AABB boundary must not NaN-miss");
        assert!((grazing_box_hit.distance - 3.5).abs() < 1e-4);

        // Ray starting directly on Box +X face (x = 2.0) pointing inward (-X) in raycast() gets true +X normal
        let face_hit = world
            .raycast([2.0, 1.0, -1.0], [-1.0, 0.0, 0.0], 5.0)
            .expect("ray starting on box face");
        assert_eq!(face_hit.body_id, 2);
        assert!(face_hit.distance.abs() < 1e-5);
        assert!((Vec3::from_array(face_hit.normal) - Vec3::X).length() < 1e-4);

        // Ray starting inside Sphere (id 3 at [6,1,0], r=1): exit hit has normal oriented against ray
        let inside_sphere = world
            .cast_ray(Vec3::new(6.0, 1.0, 0.0), Vec3::X, 5.0)
            .expect("ray inside sphere exits at r=1");
        assert!((inside_sphere.distance - 1.0).abs() < 1e-4);
        assert!(inside_sphere.normal.dot(Vec3::X) <= 0.0);

        // ConvexHullCollider AcousticRaycaster ignores t == 0 at center and hits when outside
        let hull = ConvexHullCollider::from_box(Vec3::ZERO, Vec3::ONE);
        assert!(hull.cast_ray(Vec3::ZERO, Vec3::X, 5.0).is_none());
        let hull_hit = hull
            .cast_ray(Vec3::new(-3.0, 0.0, 0.0), Vec3::X, 5.0)
            .expect("convex hull hit from outside");
        assert!((hull_hit.distance - 2.0).abs() < 1e-3);
        assert!(hull_hit.normal.dot(Vec3::X) <= 0.0);

        // PhysicsAcousticRaycaster per-body absorption + extra trimesh + trigger toggle
        let mut adapter = PhysicsAcousticRaycaster::from_physics(&world)
            .with_default_absorption(0.3)
            .with_body_absorption(2, 0.85);
        adapter.add_trimesh(&wall_mesh, 0.6);

        let mesh_first = adapter
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("wall_mesh at z=0 is closer than box at z=-0.5");
        assert!((mesh_first.distance - 3.0).abs() < 1e-4);
        assert!((mesh_first.absorption - 0.6).abs() < 1e-5);

        let box_hit = PhysicsAcousticRaycaster::from_physics(&world)
            .with_body_absorption(2, 0.85)
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("box hit with custom absorption");
        assert!((box_hit.absorption - 0.85).abs() < 1e-5);

        let trigger_hit = PhysicsAcousticRaycaster::from_physics(&world)
            .with_ignore_triggers(false)
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("trigger hit when ignore_triggers=false");
        assert!((trigger_hit.distance - 1.75).abs() < 1e-4);

        // AcousticWorld occlusion & trace directly against PhysicsWorld
        let aw = AcousticWorld::default();
        let occ = aw.trace_occlusion(&world, Vec3::new(0.0, 1.0, 2.0), Vec3::new(0.0, 1.0, -3.0));
        assert!(occ > 0.65, "box should occlude AcousticWorld ray bundle: {occ}");
        let trace = aw.trace_acoustics(
            &world,
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(0.0, 1.0, -3.0),
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
        );
        assert!(trace.occlusion > 0.65);
        assert!(trace.enclosure_ratio > 0.0);
    }
}
