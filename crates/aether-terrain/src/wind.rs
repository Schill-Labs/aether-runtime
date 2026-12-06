//! Per-species foliage wind parameters bridging scatter rules to Aether's jiggle/wind runtime
//! and GPU foliage vertex shaders (Pivot Painter / SpeedTree-style hierarchical bending).

use aether_diag::{codes, Diagnostic};
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// Per-species wind response parameters authored in scatter rules.
///
/// Spring fields (`stiffness`, `damping`, `drag`, `inertia`, `wind_variation`, `lod_distance_m`)
/// mirror `aether-core::jiggle::EDITOR_PARAMS` ranges so scatter species can feed the jiggle/wind
/// solver directly without taking `aether-core` as a dependency.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeciesWindParams {
    /// False for rigid props (boulders, ruins) so runtime skips wind simulation.
    pub enabled: bool,
    /// Spring stiffness in `0.0..=1.0` (`jiggle` range).
    pub stiffness: f32,
    /// Velocity damping in `0.0..=80.0` `1/s` (`jiggle` range).
    pub damping: f32,
    /// Aerodynamic wind drag in `0.0..=40.0` `1/s` (`jiggle` range).
    pub drag: f32,
    /// Motion inertia retention in `0.0..=1.0` (`jiggle` range).
    pub inertia: f32,
    /// Multiplier on global weather wind speed (`0.0..=5.0`, matches `JiggleComponent::wind_scale`).
    pub wind_scale: f32,
    /// Per-instance wind turbulence amplitude in `0.0..=50.0` m/s (`jiggle` range).
    pub wind_variation: f32,
    /// Distance beyond which secondary spring/wind simulation fades out (`0.0..=10_000.0` m).
    pub lod_distance_m: f32,
    /// Primary trunk/stem bend compliance (`0.0..=2.0`, Pivot Painter hierarchy level 1).
    pub trunk_bend: f32,
    /// Secondary branch sway amplitude in meters (`0.0..=2.0`, hierarchy level 2).
    pub branch_amplitude: f32,
    /// Secondary branch oscillation frequency in Hz (`0.0..=20.0`).
    pub branch_frequency_hz: f32,
    /// High-frequency leaf/blade flutter amplitude (`0.0..=1.0`, hierarchy level 3-4).
    pub leaf_flutter_amplitude: f32,
    /// Leaf/blade flutter frequency in Hz (`0.0..=40.0`).
    pub leaf_flutter_frequency_hz: f32,
    /// Gust response gain (`0.0..=4.0`).
    pub gust_response: f32,
    /// Approximate foliage bend pivot height above ground in meters (`0.0..=100.0`).
    pub pivot_height_m: f32,
}

impl Default for SpeciesWindParams {
    fn default() -> Self {
        Self::conifer_tree()
    }
}

impl SpeciesWindParams {
    /// Rigid static prop (rocks, cliffs, masonry) with wind disabled.
    pub const fn static_prop() -> Self {
        Self {
            enabled: false,
            stiffness: 1.0,
            damping: 20.0,
            drag: 0.0,
            inertia: 0.0,
            wind_scale: 0.0,
            wind_variation: 0.0,
            lod_distance_m: 0.0,
            trunk_bend: 0.0,
            branch_amplitude: 0.0,
            branch_frequency_hz: 0.0,
            leaf_flutter_amplitude: 0.0,
            leaf_flutter_frequency_hz: 0.0,
            gust_response: 0.0,
            pivot_height_m: 0.0,
        }
    }

    /// Tall conifer / pine tree: stiff trunk, moderate bough sway, fine needle shimmer.
    pub const fn conifer_tree() -> Self {
        Self {
            enabled: true,
            stiffness: 0.72,
            damping: 8.0,
            drag: 1.2,
            inertia: 0.80,
            wind_scale: 0.85,
            wind_variation: 1.4,
            lod_distance_m: 160.0,
            trunk_bend: 0.14,
            branch_amplitude: 0.22,
            branch_frequency_hz: 0.85,
            leaf_flutter_amplitude: 0.06,
            leaf_flutter_frequency_hz: 4.5,
            gust_response: 1.15,
            pivot_height_m: 12.0,
        }
    }

    /// Broadleaf deciduous tree: supple crown and livelier leaf flutter.
    pub const fn deciduous_tree() -> Self {
        Self {
            enabled: true,
            stiffness: 0.60,
            damping: 7.0,
            drag: 1.8,
            inertia: 0.75,
            wind_scale: 1.0,
            wind_variation: 2.0,
            lod_distance_m: 150.0,
            trunk_bend: 0.18,
            branch_amplitude: 0.30,
            branch_frequency_hz: 1.05,
            leaf_flutter_amplitude: 0.14,
            leaf_flutter_frequency_hz: 6.2,
            gust_response: 1.35,
            pivot_height_m: 9.0,
        }
    }

    /// Forest understory shrub / fern.
    pub const fn shrub() -> Self {
        Self {
            enabled: true,
            stiffness: 0.45,
            damping: 9.5,
            drag: 2.4,
            inertia: 0.65,
            wind_scale: 1.1,
            wind_variation: 2.4,
            lod_distance_m: 90.0,
            trunk_bend: 0.28,
            branch_amplitude: 0.18,
            branch_frequency_hz: 1.6,
            leaf_flutter_amplitude: 0.18,
            leaf_flutter_frequency_hz: 7.5,
            gust_response: 1.5,
            pivot_height_m: 1.2,
        }
    }

    /// Dense meadow grass blade clusters with high bend compliance and gust wave response.
    pub const fn meadow_grass() -> Self {
        Self {
            enabled: true,
            stiffness: 0.32,
            damping: 12.0,
            drag: 3.5,
            inertia: 0.55,
            wind_scale: 1.35,
            wind_variation: 3.2,
            lod_distance_m: 65.0,
            trunk_bend: 0.62,
            branch_amplitude: 0.12,
            branch_frequency_hz: 2.2,
            leaf_flutter_amplitude: 0.22,
            leaf_flutter_frequency_hz: 9.5,
            gust_response: 1.85,
            pivot_height_m: 0.45,
        }
    }

    /// Convert species wind settings + instantaneous world wind vector into a jiggle-compatible
    /// parameter payload (`wind` clamped to `[-100, 100]` m/s, `wind_variation` in `[0, 50]` m/s).
    pub fn to_jiggle_params(&self, world_wind_mps: [f32; 3], gust_mps: f32) -> JiggleWindParams {
        if !self.enabled {
            return JiggleWindParams {
                wind: [0.0; 3],
                wind_variation: 0.0,
                stiffness: self.stiffness.clamp(0.0, 1.0),
                damping: self.damping.clamp(0.0, 80.0),
                drag: 0.0,
                inertia: 0.0,
                lod_distance: 0.0,
            };
        }
        let scale = self.wind_scale.clamp(0.0, 5.0);
        let wind = [
            (world_wind_mps[0] * scale).clamp(-100.0, 100.0),
            (world_wind_mps[1] * scale).clamp(-100.0, 100.0),
            (world_wind_mps[2] * scale).clamp(-100.0, 100.0),
        ];
        let variation =
            (self.wind_variation + gust_mps.max(0.0) * self.gust_response).clamp(0.0, 50.0);
        JiggleWindParams {
            wind,
            wind_variation: variation,
            stiffness: self.stiffness.clamp(0.0, 1.0),
            damping: self.damping.clamp(0.0, 80.0),
            drag: self.drag.clamp(0.0, 40.0),
            inertia: self.inertia.clamp(0.0, 1.0),
            lod_distance: self.lod_distance_m.clamp(0.0, 10_000.0),
        }
    }

    /// Pack species wind parameters into a GPU uniform buffer payload (`Pod` + `Zeroable`).
    pub fn to_gpu_uniform(&self) -> GpuFoliageWindUniform {
        if !self.enabled {
            return GpuFoliageWindUniform::zeroed();
        }
        GpuFoliageWindUniform {
            primary_branch: [
                self.trunk_bend,
                self.branch_amplitude,
                self.branch_frequency_hz,
                self.leaf_flutter_amplitude,
            ],
            flutter_gust: [
                self.leaf_flutter_frequency_hz,
                self.gust_response,
                self.wind_scale,
                self.pivot_height_m,
            ],
        }
    }

    /// Validate all fields against physical & `jiggle` solver limits, pushing `AE-TER-0304` diagnostics.
    pub fn validate(&self, span_prefix: &str, diags: &mut Vec<Diagnostic>) {
        let check = |name: &str, val: f32, lo: f32, hi: f32, out: &mut Vec<Diagnostic>| {
            if !val.is_finite() || val < lo || val > hi {
                out.push(
                    Diagnostic::new(
                        &codes::TER_SCATTER_WIND,
                        format!("wind.{name} must be finite and in {lo}..={hi} (got {val})"),
                    )
                    .with_span(format!("{span_prefix}.wind.{name}")),
                );
            }
        };
        check("stiffness", self.stiffness, 0.0, 1.0, diags);
        check("damping", self.damping, 0.0, 80.0, diags);
        check("drag", self.drag, 0.0, 40.0, diags);
        check("inertia", self.inertia, 0.0, 1.0, diags);
        check("wind_scale", self.wind_scale, 0.0, 5.0, diags);
        check("wind_variation", self.wind_variation, 0.0, 50.0, diags);
        check("lod_distance_m", self.lod_distance_m, 0.0, 10_000.0, diags);
        check("trunk_bend", self.trunk_bend, 0.0, 2.0, diags);
        check("branch_amplitude", self.branch_amplitude, 0.0, 2.0, diags);
        check(
            "branch_frequency_hz",
            self.branch_frequency_hz,
            0.0,
            20.0,
            diags,
        );
        check(
            "leaf_flutter_amplitude",
            self.leaf_flutter_amplitude,
            0.0,
            1.0,
            diags,
        );
        check(
            "leaf_flutter_frequency_hz",
            self.leaf_flutter_frequency_hz,
            0.0,
            40.0,
            diags,
        );
        check("gust_response", self.gust_response, 0.0, 4.0, diags);
        check("pivot_height_m", self.pivot_height_m, 0.0, 100.0, diags);
    }
}

/// Wind drive parameters matching `aether-core::jiggle` solver ranges (`set_wind` / chain config).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JiggleWindParams {
    /// Scaled 3D wind velocity in m/s (`[-100, 100]` per axis).
    pub wind: [f32; 3],
    /// Instantaneous gust/turbulence amplitude in m/s (`[0, 50]`).
    pub wind_variation: f32,
    /// Chain stiffness (`[0, 1]`).
    pub stiffness: f32,
    /// Chain velocity damping (`[0, 80]` `1/s`).
    pub damping: f32,
    /// Chain aerodynamic drag (`[0, 40]` `1/s`).
    pub drag: f32,
    /// Chain inertia (`[0, 1]`).
    pub inertia: f32,
    /// Simulation LOD cutoff distance in meters (`[0, 10_000]`).
    pub lod_distance: f32,
}

/// GPU-ready packed wind parameters for instanced foliage vertex shaders (`#[repr(C)]`, 32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuFoliageWindUniform {
    /// `[trunk_bend, branch_amplitude, branch_frequency_hz, leaf_flutter_amplitude]`.
    pub primary_branch: [f32; 4],
    /// `[leaf_flutter_frequency_hz, gust_response, wind_scale, pivot_height_m]`.
    pub flutter_gust: [f32; 4],
}
