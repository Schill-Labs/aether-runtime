//! Camera exposure model, 64-bin log-luminance histogram auto-exposure solver, and temporal adaptation.
//!
//! Aligns with Frostbite (Lagarde & de Rousiers 2014), Unreal Engine Histogram Auto-Exposure,
//! and Aether's GPU `CinemaPostConfig` histogram compute pass (`crates/aether-render/src/cinema_post.rs`).

use crate::units::{
    ev100_from_camera, ev100_from_luminance, exposure_multiplier_from_ev100,
    CALIBRATION_K_REFLECTED,
};
use serde::{Deserialize, Serialize};

/// Camera exposure control mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExposureMode {
    /// Manual exposure specified directly in EV100 stops.
    ManualEv100,
    /// Manual exposure derived from physical camera aperture, shutter speed, and ISO.
    ManualPhysicalCamera,
    /// Automatic log-luminance histogram metering with percentile trimming and temporal adaptation.
    AutoHistogram,
}

/// Metering weighting pattern for histogram auto-exposure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeteringMode {
    /// Uniform weight across the entire viewport.
    Average,
    /// Higher weight on the central 50% of the frame (cinema default).
    CenterWeighted,
    /// Tight central spot metering (10% radius).
    Spot,
}

/// Physical thin-lens camera parameters for [`ExposureMode::ManualPhysicalCamera`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicalCameraSettings {
    /// Lens f-number `N` (e.g., `1.4`, `2.8`, `8.0`, `16.0`).
    pub aperture_fstop: f64,
    /// Shutter integration time `t` in seconds (e.g., `1/125 = 0.008`, `1/60 = 0.016667`).
    pub shutter_speed_s: f64,
    /// Sensor ISO sensitivity (e.g., `100.0`, `400.0`, `1600.0`).
    pub iso: f64,
}

impl PhysicalCameraSettings {
    /// Sunny 16 rule baseline (`f/16`, `1/125 s`, `ISO 100` -> `EV100 ≈ 14.97`).
    pub fn sunny_16() -> Self {
        Self {
            aperture_fstop: 16.0,
            shutter_speed_s: 1.0 / 125.0,
            iso: 100.0,
        }
    }

    /// Neutral studio look-dev baseline (`f/4.0`, `1/60 s`, `ISO 100` -> `EV100 ≈ 9.91`).
    pub fn studio_neutral() -> Self {
        Self {
            aperture_fstop: 4.0,
            shutter_speed_s: 1.0 / 60.0,
            iso: 100.0,
        }
    }

    /// Compute `EV100` from these camera parameters.
    pub fn ev100(&self) -> f64 {
        ev100_from_camera(self.aperture_fstop, self.shutter_speed_s, self.iso)
    }
}

impl Default for PhysicalCameraSettings {
    fn default() -> Self {
        Self::studio_neutral()
    }
}

/// Log-luminance histogram auto-exposure parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoExposureHistogramParams {
    /// Lower EV100 adaptation clamp.
    pub min_ev100: f64,
    /// Upper EV100 adaptation clamp.
    pub max_ev100: f64,
    /// Lower histogram tail percentile discarded (`0.15` matches `cinema_post.rs`).
    pub low_percentile: f64,
    /// Upper histogram tail percentile discarded (`0.90` matches `cinema_post.rs`).
    pub high_percentile: f64,
    /// Number of log2 luminance bins (`64` matches `cinema_post.rs`).
    pub histogram_bins: u32,
    /// Minimum log2 luminance (`cd/m²`) mapped to bin 1 (bin 0 captures near-black pixels).
    pub min_log2_luminance: f64,
    /// Maximum log2 luminance (`cd/m²`) mapped to the top bin.
    pub max_log2_luminance: f64,
    /// Brightening adaptation rate in stops per second (`EV/s`, dark -> bright).
    pub adapt_speed_up_stops_per_s: f64,
    /// Darkening adaptation rate in stops per second (`EV/s`, bright -> dark).
    pub adapt_speed_down_stops_per_s: f64,
    /// Reflected light-meter calibration constant `K` (ISO 2720 / Frostbite `12.5`).
    pub calibration_k: f64,
    /// Spatial metering pattern.
    pub metering_mode: MeteringMode,
}

impl Default for AutoExposureHistogramParams {
    fn default() -> Self {
        Self {
            min_ev100: -4.0,
            max_ev100: 16.0,
            low_percentile: 0.15,
            high_percentile: 0.90,
            histogram_bins: 64,
            min_log2_luminance: -10.0,
            max_log2_luminance: 18.0,
            adapt_speed_up_stops_per_s: 3.0,
            adapt_speed_down_stops_per_s: 1.5,
            calibration_k: CALIBRATION_K_REFLECTED,
            metering_mode: MeteringMode::CenterWeighted,
        }
    }
}

/// Complete camera exposure configuration stored in a look-dev preset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExposureConfig {
    /// Exposure mode (`manual_ev100`, `manual_physical_camera`, `auto_histogram`).
    pub mode: ExposureMode,
    /// Manual target EV100 (used when `mode == ManualEv100`, and as initial seed for `AutoHistogram`).
    pub manual_ev100: f64,
    /// Physical camera parameters (used when `mode == ManualPhysicalCamera`).
    pub camera: PhysicalCameraSettings,
    /// Exposure compensation bias in stops (`+1.0` doubles scene brightness, `-1.0` halves it).
    pub compensation_ev: f64,
    /// Histogram auto-exposure parameters.
    pub histogram: AutoExposureHistogramParams,
    /// Apply pre-exposure scale before storing into `RGBA16F` buffers to preserve FP16 precision on outdoor scenes.
    pub pre_exposure_enabled: bool,
}

impl ExposureConfig {
    /// Manual EV100 exposure preset with zero compensation.
    pub fn manual(ev100: f64) -> Self {
        Self {
            mode: ExposureMode::ManualEv100,
            manual_ev100: ev100,
            camera: PhysicalCameraSettings::default(),
            compensation_ev: 0.0,
            histogram: AutoExposureHistogramParams::default(),
            pre_exposure_enabled: true,
        }
    }

    /// Auto-histogram exposure preset clamped to `[min_ev, max_ev]` with `initial_ev` seed and `compensation_ev`.
    pub fn auto_histogram(
        initial_ev100: f64,
        min_ev100: f64,
        max_ev100: f64,
        compensation_ev: f64,
    ) -> Self {
        Self {
            mode: ExposureMode::AutoHistogram,
            manual_ev100: initial_ev100,
            camera: PhysicalCameraSettings::default(),
            compensation_ev,
            histogram: AutoExposureHistogramParams {
                min_ev100,
                max_ev100,
                ..AutoExposureHistogramParams::default()
            },
            pre_exposure_enabled: true,
        }
    }

    /// Compute the effective EV100 given an optional metered scene EV100 (for `AutoHistogram`).
    ///
    /// Positive `compensation_ev` brightens the image by *lowering* effective EV100 (`effective = base - comp`),
    /// matching physical camera EC dials, Frostbite, Unreal, and `cinema_post.rs`.
    pub fn effective_ev100(&self, metered_ev100: Option<f64>) -> f64 {
        let base = match self.mode {
            ExposureMode::ManualEv100 => self.manual_ev100,
            ExposureMode::ManualPhysicalCamera => self.camera.ev100(),
            ExposureMode::AutoHistogram => {
                let raw = metered_ev100.unwrap_or(self.manual_ev100);
                if self.histogram.min_ev100.is_finite() && self.histogram.max_ev100.is_finite() {
                    let lo = self.histogram.min_ev100.min(self.histogram.max_ev100);
                    let hi = self.histogram.min_ev100.max(self.histogram.max_ev100);
                    raw.clamp(lo, hi)
                } else {
                    raw
                }
            }
        };
        base - self.compensation_ev
    }

    /// Linear exposure scale factor `1 / (1.2 * 2^effective_ev100)`.
    pub fn exposure_multiplier(&self, metered_ev100: Option<f64>) -> f64 {
        exposure_multiplier_from_ev100(self.effective_ev100(metered_ev100))
    }
}

impl Default for ExposureConfig {
    fn default() -> Self {
        Self::manual(9.0)
    }
}

/// Output of the deterministic CPU log-luminance histogram solver.
#[derive(Clone, Debug, PartialEq)]
pub struct HistogramExposureResult {
    /// Trimmed mean log2 luminance across kept histogram bins.
    pub average_log2_luminance: f64,
    /// Trimmed geometric-mean luminance in `nits` (`cd/m²`).
    pub average_luminance_nits: f64,
    /// Unclamped metered `EV100`.
    pub raw_ev100: f64,
    /// Clamped and compensation-adjusted target `EV100`.
    pub target_ev100: f64,
    /// Resulting linear exposure multiplier `1 / (1.2 * 2^target_ev100)`.
    pub exposure_multiplier: f64,
    /// Count of non-black samples accumulated into bins `1..bins`.
    pub active_samples: u64,
    /// Per-bin sample counts (length equals `params.histogram_bins`).
    pub bins: Vec<u64>,
}

/// Deterministic CPU reference implementation of log-luminance histogram auto-exposure.
///
/// Mirrors `crates/aether-render/src/cinema_post.rs::HIST_EXPOSURE_WGSL`:
/// - Bin 0 captures near-black pixels (`lum < 1e-4 nits`) and is excluded from the metered average.
/// - Remaining bins evenly partition `[min_log2_luminance, max_log2_luminance]`.
/// - Trims bottom `low_percentile` and top `1 - high_percentile` samples before computing weighted log2 mean.
pub fn solve_histogram_ev100(
    luminances_nits: &[f64],
    compensation_ev: f64,
    params: &AutoExposureHistogramParams,
) -> HistogramExposureResult {
    let bin_count = params.histogram_bins.clamp(2, 256) as usize;
    let mut bins = vec![0u64; bin_count];
    let log_range = (params.max_log2_luminance - params.min_log2_luminance).max(1.0e-4);
    let inv_range = 1.0 / log_range;
    let active_bin_span = (bin_count - 2) as f64;

    for &lum in luminances_nits {
        if !lum.is_finite() || lum < 1.0e-4 {
            bins[0] += 1;
            continue;
        }
        let norm = ((lum.log2() - params.min_log2_luminance) * inv_range).clamp(0.0, 1.0);
        let idx = ((norm * active_bin_span) as usize + 1).min(bin_count - 1);
        bins[idx] += 1;
    }

    let total: u64 = bins.iter().skip(1).sum();
    if total == 0 {
        let target_ev = params.min_ev100 - compensation_ev;
        return HistogramExposureResult {
            average_log2_luminance: params.min_log2_luminance,
            average_luminance_nits: params.min_log2_luminance.exp2(),
            raw_ev100: params.min_ev100,
            target_ev100: target_ev,
            exposure_multiplier: exposure_multiplier_from_ev100(target_ev),
            active_samples: 0,
            bins,
        };
    }

    let low_cut = ((total as f64) * params.low_percentile.clamp(0.0, 0.99)).floor() as u64;
    let high_cut = ((total as f64) * params.high_percentile.clamp(0.01, 1.0))
        .ceil()
        .max((low_cut + 1) as f64) as u64;

    let mut seen = 0u64;
    let mut weighted_sum = 0.0_f64;
    let mut weight_count = 0.0_f64;
    let denom = (bin_count - 1) as f64;

    for (i, &count) in bins.iter().enumerate().skip(1) {
        let next_seen = seen + count;
        if next_seen > low_cut && seen < high_cut {
            let kept = next_seen.min(high_cut) - seen.max(low_cut);
            let bin_norm = (i as f64 - 0.5) / denom;
            let bin_log_lum = params.min_log2_luminance + bin_norm * log_range;
            weighted_sum += bin_log_lum * (kept as f64);
            weight_count += kept as f64;
        }
        seen = next_seen;
    }

    let avg_log2 = if weight_count > 0.0 {
        weighted_sum / weight_count
    } else {
        0.0
    };
    let avg_lum = avg_log2.exp2();
    let raw_ev = ev100_from_luminance(avg_lum.max(1.0e-6), params.calibration_k);
    let lo = params.min_ev100.min(params.max_ev100);
    let hi = params.min_ev100.max(params.max_ev100);
    let target_ev = if lo.is_finite() && hi.is_finite() {
        raw_ev.clamp(lo, hi) - compensation_ev
    } else {
        raw_ev - compensation_ev
    };

    HistogramExposureResult {
        average_log2_luminance: avg_log2,
        average_luminance_nits: avg_lum,
        raw_ev100: raw_ev,
        target_ev100: target_ev,
        exposure_multiplier: exposure_multiplier_from_ev100(target_ev),
        active_samples: total,
        bins,
    }
}

/// Exponential temporal eye adaptation step in EV100 stops (`current_ev` -> `target_ev` over `dt_s`).
///
/// Uses `speed_up` when the scene brightens (`target_ev > current_ev`, iris closes faster)
/// and `speed_down` when the scene darkens (`target_ev < current_ev`, dark adaptation is slower),
/// matching `1 - exp(-dt * speed)`.
pub fn step_adaptation_ev100(
    current_ev100: f64,
    target_ev100: f64,
    dt_s: f64,
    adapt_speed_up: f64,
    adapt_speed_down: f64,
) -> f64 {
    if dt_s <= 0.0 {
        return current_ev100;
    }
    let speed = if target_ev100 > current_ev100 {
        adapt_speed_up
    } else {
        adapt_speed_down
    };
    let alpha = 1.0 - (-dt_s * speed.max(0.0)).exp();
    current_ev100 + (target_ev100 - current_ev100) * alpha.clamp(0.0, 1.0)
}
