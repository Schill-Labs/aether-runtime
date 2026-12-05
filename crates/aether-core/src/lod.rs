//! Runtime LOD selection: `LodGroup`, perspective screen-size projection,
//! hysteresis anti-popping, `lod_bias` (wired to [`crate::world_doc::MeshRef::lod_bias`]),
//! dithered cross-fade blending, and debug forced-LOD overrides.

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::world_doc::{CameraDef, MeshRef, Transform, UnifiedEntity};

/// Default relative hysteresis band (±5%) around each LOD transition threshold.
pub const DEFAULT_LOD_HYSTERESIS: f32 = 0.05;
/// Maximum allowed relative hysteresis or cross-fade half-width (keeps bands well-formed).
pub const MAX_LOD_BAND: f32 = 0.45;
/// Maximum absolute LOD bias (matches `aether-host`'s `2^bias` clamp range).
pub const MAX_LOD_BIAS: f32 = 16.0;

/// Bounding sphere used for perspective screen-size projection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LodBoundingSphere {
    /// Sphere center in local or world space.
    pub center: [f32; 3],
    /// Non-negative sphere radius in the same space.
    pub radius: f32,
}

impl LodBoundingSphere {
    /// Construct a sphere, sanitizing negative or non-finite radii to `0.0`.
    pub fn new(center: [f32; 3], radius: f32) -> Self {
        let r = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            0.0
        };
        Self { center, radius: r }
    }

    /// Enclosing sphere around an axis-aligned bounding box (e.g. [`MeshRef::bounds_min`]/`bounds_max`).
    pub fn from_aabb(bounds_min: [f32; 3], bounds_max: [f32; 3]) -> Self {
        let min = Vec3::from_array(bounds_min);
        let max = Vec3::from_array(bounds_max);
        if !min.is_finite() || !max.is_finite() {
            return Self::default();
        }
        let center = (min + max) * 0.5;
        let radius = ((max - min) * 0.5).length();
        Self::new(center.to_array(), radius)
    }

    /// Tight deterministic bounding sphere from vertex positions (AABB center + max vertex radius).
    pub fn from_positions(positions: &[[f32; 3]]) -> Self {
        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);
        let mut any = false;
        for &p in positions {
            let v = Vec3::from_array(p);
            if !v.is_finite() {
                continue;
            }
            any = true;
            min_p = min_p.min(v);
            max_p = max_p.max(v);
        }
        if !any {
            return Self::default();
        }
        let center = (min_p + max_p) * 0.5;
        let mut r_sq = 0.0f32;
        for &p in positions {
            let v = Vec3::from_array(p);
            if v.is_finite() {
                r_sq = r_sq.max((v - center).length_squared());
            }
        }
        Self::new(center.to_array(), r_sq.sqrt())
    }

    /// Transform a local-space sphere into world space using a column-major 4x4 matrix.
    /// Scales radius conservatively by the largest basis axis length.
    pub fn transform_by_matrix(&self, world_matrix: &[[f32; 4]; 4]) -> Self {
        let m = Mat4::from_cols_array_2d(world_matrix);
        let world_center = m.transform_point3(Vec3::from_array(self.center));
        let max_scale = m
            .x_axis
            .truncate()
            .length()
            .max(m.y_axis.truncate().length())
            .max(m.z_axis.truncate().length());
        Self::new(world_center.to_array(), self.radius.max(0.0) * max_scale)
    }

    /// Transform a local-space sphere by a [`Transform`].
    pub fn transform_by(&self, transform: &Transform) -> Self {
        self.transform_by_matrix(&transform.local_matrix().to_cols_array_2d())
    }
}

/// Perspective camera parameters needed for screen-size LOD projection.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodCamera {
    /// Camera world-space position.
    pub position: [f32; 3],
    /// Vertical field of view in radians.
    pub fov_y_rad: f32,
    /// Viewport width in pixels.
    pub viewport_width: u32,
    /// Viewport height in pixels.
    pub viewport_height: u32,
    /// Near clip distance (guards division when camera sits inside/on the sphere center).
    pub znear: f32,
}

impl LodCamera {
    /// Create a perspective camera from vertical FOV in degrees and viewport dimensions.
    pub fn new(
        position: [f32; 3],
        fov_y_deg: f32,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Self {
        let fov_deg = if fov_y_deg.is_finite() {
            fov_y_deg.clamp(1.0, 179.0)
        } else {
            55.0
        };
        Self {
            position,
            fov_y_rad: fov_deg.to_radians(),
            viewport_width,
            viewport_height,
            znear: 0.1,
        }
    }

    /// Build from a [`CameraDef`] in `world_doc` plus world position and viewport size.
    pub fn from_camera_def(
        position: [f32; 3],
        camera: &CameraDef,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Self {
        let mut cam = Self::new(position, camera.fov_deg, viewport_width, viewport_height);
        if camera.znear.is_finite() && camera.znear > 0.0 {
            cam.znear = camera.znear;
        }
        cam
    }
}

/// One level entry inside a [`LodGroup`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodLevelDesc {
    /// LOD index (`0` = highest detail).
    pub level: u32,
    /// Optional mesh asset path or sibling identifier (e.g. `SM_Prop_LOD1.obj`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_path: Option<String>,
    /// Normalized screen-height transition threshold in `(0.0, 1.0]`.
    /// Level `0` is active above `levels[1].screen_size_threshold`; level `k >= 1` is entered
    /// when the biased projected screen size falls to or below `levels[k].screen_size_threshold`.
    pub screen_size_threshold: f32,
    /// Measured world-space geometric error relative to LOD0 (`0.0` for LOD0).
    #[serde(default)]
    pub geometric_error: f32,
    /// Triangle count for telemetry and budgets.
    #[serde(default)]
    pub triangle_count: u32,
}

/// Dithered cross-fade blend between the selected primary LOD and an adjacent level.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodCrossFade {
    /// Secondary LOD index drawn alongside `primary_lod` with complementary screen-door dither.
    pub secondary_lod: u32,
    /// Dither weight in `(0.0, 1.0)` for `secondary_lod` (`primary_lod` has weight `1.0 - factor`).
    pub factor: f32,
}

/// Persistent per-instance state used to apply hysteresis across frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LodSelectionState {
    /// Previously selected LOD index (`None` before first evaluation).
    pub current_lod: Option<u32>,
    /// Whether the instance was culled on the previous evaluation.
    pub culled: bool,
}

/// Result of evaluating a [`LodGroup`] for one view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodSelection {
    /// Selected primary LOD index (`0` = finest).
    pub level: u32,
    /// True when culled below `cull_screen_size`.
    pub culled: bool,
    /// True when `forced_lod` overrode distance-based selection.
    pub forced: bool,
    /// Unbiased projected sphere diameter divided by viewport height.
    pub screen_size: f32,
    /// Projected screen size after applying `lod_bias` (`screen_size * 2^(-bias)`).
    pub effective_screen_size: f32,
    /// Unbiased projected sphere diameter in viewport pixels.
    pub projected_diameter_px: f32,
    /// Optional dithered cross-fade with the neighboring LOD across a transition band.
    pub cross_fade: Option<LodCrossFade>,
}

/// Component data describing a mesh's LOD chain and runtime selection rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodGroup {
    /// Local-space bounding sphere used for screen-size projection.
    pub bounds: LodBoundingSphere,
    /// Ordered levels from finest (`0`) to coarsest (`n - 1`) with strictly decreasing thresholds.
    pub levels: Vec<LodLevelDesc>,
    /// Relative hysteresis band around each transition threshold (e.g. `0.05` = ±5%).
    #[serde(default = "default_hysteresis")]
    pub hysteresis: f32,
    /// Group-level LOD bias (same sign convention as [`MeshRef::lod_bias`]):
    /// positive shifts toward coarser LODs (lower detail); negative shifts toward finer LODs.
    #[serde(default)]
    pub lod_bias: f32,
    /// Half-width of the dithered cross-fade zone as a fraction of the transition threshold.
    /// `0.0` disables cross-fade output.
    #[serde(default)]
    pub cross_fade_width: f32,
    /// Optional normalized screen-size threshold below which the group is culled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cull_screen_size: Option<f32>,
    /// Debug override that pins selection to a specific LOD index (clamped to valid range).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forced_lod: Option<u32>,
}

fn default_hysteresis() -> f32 {
    DEFAULT_LOD_HYSTERESIS
}

impl LodGroup {
    /// Create a `LodGroup` with default hysteresis (`0.05`), zero bias, and no forced override.
    pub fn new(bounds: LodBoundingSphere, levels: Vec<LodLevelDesc>) -> Self {
        Self {
            bounds,
            levels,
            hysteresis: DEFAULT_LOD_HYSTERESIS,
            lod_bias: 0.0,
            cross_fade_width: 0.0,
            cull_screen_size: None,
            forced_lod: None,
        }
    }

    /// Build a `LodGroup` initialized from a `world_doc` [`MeshRef`]'s AABB bounds and `lod_bias`.
    pub fn from_mesh_ref(mesh: &MeshRef, levels: Vec<LodLevelDesc>) -> Self {
        let mut group = Self::new(
            LodBoundingSphere::from_aabb(mesh.bounds_min, mesh.bounds_max),
            levels,
        );
        group.lod_bias = sanitize_bias(mesh.lod_bias);
        group
    }

    /// Set the relative hysteresis band (clamped to `[0.0, 0.45]`).
    pub fn with_hysteresis(mut self, hysteresis: f32) -> Self {
        self.hysteresis = sanitize_band(hysteresis);
        self
    }

    /// Set group-level `lod_bias`. Positive = coarser, negative = finer.
    pub fn with_lod_bias(mut self, lod_bias: f32) -> Self {
        self.lod_bias = sanitize_bias(lod_bias);
        self
    }

    /// Enable dithered cross-fade across `[T*(1-w), T*(1+w)]` (`0.0` disables).
    pub fn with_cross_fade_width(mut self, width: f32) -> Self {
        self.cross_fade_width = sanitize_band(width);
        self
    }

    /// Set optional screen-size cull threshold.
    pub fn with_cull_screen_size(mut self, cull: Option<f32>) -> Self {
        self.cull_screen_size = cull.filter(|v| v.is_finite() && *v > 0.0);
        self
    }

    /// Set or clear debug forced-LOD override.
    pub fn with_forced_lod(mut self, forced: Option<u32>) -> Self {
        self.forced_lod = forced;
        self
    }

    /// Select the active LOD level for `world_bounds` given `camera`, persistent `state`,
    /// and any additional `extra_lod_bias` (e.g. entity `MeshRef::lod_bias` + global quality bias).
    pub fn select(
        &self,
        world_bounds: LodBoundingSphere,
        camera: &LodCamera,
        state: &mut LodSelectionState,
        extra_lod_bias: f32,
    ) -> LodSelection {
        let (screen_size, projected_diameter_px) =
            compute_projected_screen_size(world_bounds, camera);
        let total_bias = (sanitize_bias(self.lod_bias) + sanitize_bias(extra_lod_bias))
            .clamp(-MAX_LOD_BIAS, MAX_LOD_BIAS);
        // Matches aether-host's `2^bias` error scaling: +1 bias halves effective screen size (coarser).
        let effective_screen_size = screen_size * 2.0_f32.powf(-total_bias);

        let n = self.levels.len();
        if n == 0 {
            state.current_lod = None;
            state.culled = true;
            return LodSelection {
                level: 0,
                culled: true,
                forced: false,
                screen_size,
                effective_screen_size,
                projected_diameter_px,
                cross_fade: None,
            };
        }

        if let Some(forced) = self.forced_lod {
            let clamped = forced.min((n - 1) as u32);
            state.current_lod = Some(clamped);
            state.culled = false;
            return LodSelection {
                level: clamped,
                culled: false,
                forced: true,
                screen_size,
                effective_screen_size,
                projected_diameter_px,
                cross_fade: None,
            };
        }

        let h = sanitize_band(self.hysteresis);

        if let Some(cull) = self.cull_screen_size.filter(|v| v.is_finite() && *v > 0.0) {
            let should_cull = match state.current_lod {
                None => effective_screen_size < cull,
                Some(_) if state.culled => effective_screen_size <= cull * (1.0 + h),
                Some(_) => effective_screen_size < cull * (1.0 - h),
            };
            if should_cull {
                let coarsest = (n - 1) as u32;
                state.current_lod = Some(coarsest);
                state.culled = true;
                return LodSelection {
                    level: coarsest,
                    culled: true,
                    forced: false,
                    screen_size,
                    effective_screen_size,
                    projected_diameter_px,
                    cross_fade: None,
                };
            }
        }
        state.culled = false;

        let cur = match state.current_lod {
            None => {
                let mut idx = 0usize;
                while idx + 1 < n
                    && effective_screen_size <= self.levels[idx + 1].screen_size_threshold
                {
                    idx += 1;
                }
                idx
            }
            Some(prev) => {
                let mut idx = (prev as usize).min(n - 1);
                while idx + 1 < n
                    && effective_screen_size
                        <= self.levels[idx + 1].screen_size_threshold * (1.0 - h)
                {
                    idx += 1;
                }
                while idx > 0
                    && effective_screen_size > self.levels[idx].screen_size_threshold * (1.0 + h)
                {
                    idx -= 1;
                }
                idx
            }
        };

        state.current_lod = Some(cur as u32);
        let cross_fade = self.compute_cross_fade(cur, effective_screen_size);

        LodSelection {
            level: cur as u32,
            culled: false,
            forced: false,
            screen_size,
            effective_screen_size,
            projected_diameter_px,
            cross_fade,
        }
    }

    /// Select LOD for a `world_doc` [`MeshRef`] and [`Transform`], automatically incorporating
    /// `mesh.lod_bias` (plus `global_lod_bias`) and falling back to `mesh`'s AABB bounds if
    /// `self.bounds.radius <= 0.0`.
    pub fn select_for_mesh(
        &self,
        mesh: &MeshRef,
        transform: &Transform,
        camera: &LodCamera,
        state: &mut LodSelectionState,
        global_lod_bias: f32,
    ) -> LodSelection {
        let local_bounds = if self.bounds.radius > 0.0 {
            self.bounds
        } else {
            LodBoundingSphere::from_aabb(mesh.bounds_min, mesh.bounds_max)
        };
        let world_bounds = local_bounds.transform_by(transform);
        self.select(
            world_bounds,
            camera,
            state,
            sanitize_bias(mesh.lod_bias) + sanitize_bias(global_lod_bias),
        )
    }

    /// Select LOD for a [`UnifiedEntity`], wiring `entity.mesh.lod_bias`, `entity.world_matrix`
    /// (or `entity.transform` when `world_matrix` is zero), and `global_lod_bias`.
    pub fn select_for_entity(
        &self,
        entity: &UnifiedEntity,
        camera: &LodCamera,
        state: &mut LodSelectionState,
        global_lod_bias: f32,
    ) -> LodSelection {
        let (mesh_bias, local_bounds) = match &entity.mesh {
            Some(mesh) => {
                let bounds = if self.bounds.radius > 0.0 {
                    self.bounds
                } else {
                    LodBoundingSphere::from_aabb(mesh.bounds_min, mesh.bounds_max)
                };
                (sanitize_bias(mesh.lod_bias), bounds)
            }
            None => (0.0, self.bounds),
        };
        let world_bounds = if matrix_is_nonzero(&entity.world_matrix) {
            local_bounds.transform_by_matrix(&entity.world_matrix)
        } else {
            local_bounds.transform_by(&entity.transform)
        };
        self.select(
            world_bounds,
            camera,
            state,
            mesh_bias + sanitize_bias(global_lod_bias),
        )
    }

    fn compute_cross_fade(&self, cur: usize, eff_screen_size: f32) -> Option<LodCrossFade> {
        let w = sanitize_band(self.cross_fade_width);
        let n = self.levels.len();
        if w <= 0.0 || n < 2 {
            return None;
        }
        // Check transition toward coarser level `cur + 1` (boundary index `cur + 1`).
        if cur + 1 < n {
            if let Some((lo, hi)) = self.transition_band(cur + 1, w) {
                if eff_screen_size > lo && eff_screen_size < hi {
                    let alpha = ((hi - eff_screen_size) / (hi - lo)).clamp(0.0, 1.0);
                    if alpha > 1e-5 && alpha < 1.0 - 1e-5 {
                        return Some(LodCrossFade {
                            secondary_lod: (cur + 1) as u32,
                            factor: alpha,
                        });
                    }
                }
            }
        }
        // Check transition toward finer level `cur - 1` (boundary index `cur`).
        if cur > 0 {
            if let Some((lo, hi)) = self.transition_band(cur, w) {
                if eff_screen_size > lo && eff_screen_size < hi {
                    let alpha = ((hi - eff_screen_size) / (hi - lo)).clamp(0.0, 1.0);
                    let secondary_weight = 1.0 - alpha;
                    if secondary_weight > 1e-5 && secondary_weight < 1.0 - 1e-5 {
                        return Some(LodCrossFade {
                            secondary_lod: (cur - 1) as u32,
                            factor: secondary_weight,
                        });
                    }
                }
            }
        }
        None
    }

    /// Non-overlapping fade interval `(lo, hi)` around threshold `levels[boundary].screen_size_threshold`.
    fn transition_band(&self, boundary: usize, w: f32) -> Option<(f32, f32)> {
        let t = self.levels.get(boundary)?.screen_size_threshold;
        if !t.is_finite() || t <= 0.0 {
            return None;
        }
        let mut lo = t * (1.0 - w);
        let mut hi = t * (1.0 + w);
        if boundary > 1 {
            let prev_t = self.levels[boundary - 1].screen_size_threshold;
            if prev_t.is_finite() && prev_t > t {
                hi = hi.min(0.5 * (t + prev_t));
            }
        }
        if boundary + 1 < self.levels.len() {
            let next_t = self.levels[boundary + 1].screen_size_threshold;
            if next_t.is_finite() && next_t < t {
                lo = lo.max(0.5 * (t + next_t));
            }
        } else if let Some(cull) = self.cull_screen_size.filter(|v| v.is_finite() && *v > 0.0) {
            if cull < t {
                lo = lo.max(cull);
            }
        }
        (hi - lo > 1e-6).then_some((lo, hi))
    }
}

/// Compute perspective projected screen size for `world_bounds` viewed by `camera`.
///
/// Returns `(screen_size_fraction, projected_diameter_px)`:
/// - `screen_size_fraction` = projected bounding-sphere diameter / viewport height
///   (`R / (max(dist, znear) * tan(fov_y / 2))`), consistent with `meshlet_cull.wgsl`'s
///   `proj_scale = 0.5 * height / tan(fov_y / 2)`.
/// - `projected_diameter_px` = `screen_size_fraction * viewport_height`.
pub fn compute_projected_screen_size(
    world_bounds: LodBoundingSphere,
    camera: &LodCamera,
) -> (f32, f32) {
    if !world_bounds.radius.is_finite()
        || world_bounds.radius <= 0.0
        || camera.viewport_width == 0
        || camera.viewport_height == 0
    {
        return (0.0, 0.0);
    }
    let center = Vec3::from_array(world_bounds.center);
    let cam_pos = Vec3::from_array(camera.position);
    if !center.is_finite() || !cam_pos.is_finite() {
        return (0.0, 0.0);
    }
    let fov_y = if camera.fov_y_rad.is_finite() {
        camera.fov_y_rad
    } else {
        55.0_f32.to_radians()
    };
    let half_fov = (fov_y * 0.5).clamp(1e-3, std::f32::consts::FRAC_PI_2 - 1e-3);
    let tan_half = half_fov.tan();
    let znear = if camera.znear.is_finite() {
        camera.znear.max(1e-4)
    } else {
        0.1
    };
    let dist = (center - cam_pos).length().max(znear);
    let vh = camera.viewport_height as f32;
    let proj_scale = 0.5 * vh / tan_half;
    let diameter_px = (2.0 * world_bounds.radius * proj_scale) / dist;
    let screen_size = diameter_px / vh;
    (screen_size, diameter_px)
}

fn sanitize_band(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, MAX_LOD_BAND)
    } else {
        0.0
    }
}

fn sanitize_bias(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-MAX_LOD_BIAS, MAX_LOD_BIAS)
    } else {
        0.0
    }
}

fn matrix_is_nonzero(m: &[[f32; 4]; 4]) -> bool {
    m.iter().flatten().any(|v| v.abs() > 1e-12)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_doc::EntityId;

    fn sample_group() -> LodGroup {
        LodGroup::new(
            LodBoundingSphere::new([0.0, 0.0, 0.0], 1.0),
            vec![
                LodLevelDesc {
                    level: 0,
                    asset_path: Some("SM_Prop.obj".into()),
                    screen_size_threshold: 1.0,
                    geometric_error: 0.0,
                    triangle_count: 1000,
                },
                LodLevelDesc {
                    level: 1,
                    asset_path: Some("SM_Prop_LOD1.obj".into()),
                    screen_size_threshold: 0.50,
                    geometric_error: 0.005,
                    triangle_count: 500,
                },
                LodLevelDesc {
                    level: 2,
                    asset_path: Some("SM_Prop_LOD2.obj".into()),
                    screen_size_threshold: 0.25,
                    geometric_error: 0.015,
                    triangle_count: 250,
                },
                LodLevelDesc {
                    level: 3,
                    asset_path: Some("SM_Prop_LOD3.obj".into()),
                    screen_size_threshold: 0.10,
                    geometric_error: 0.04,
                    triangle_count: 125,
                },
            ],
        )
    }

    fn camera_for_screen_size(target_screen_size: f32, fov_y_deg: f32) -> LodCamera {
        let tan_half = (fov_y_deg.to_radians() * 0.5).tan();
        let dist = 1.0 / (target_screen_size * tan_half);
        LodCamera::new([0.0, 0.0, dist], fov_y_deg, 1920, 1080)
    }

    #[test]
    fn projected_screen_size_matches_perspective_geometry() {
        let sphere = LodBoundingSphere::new([0.0, 0.0, 0.0], 1.0);
        // At fov_y = 90 deg, tan(45 deg) = 1.0, so screen_size = R / dist.
        let cam = LodCamera::new([0.0, 0.0, 4.0], 90.0, 1920, 1080);
        let (frac, px) = compute_projected_screen_size(sphere, &cam);
        assert!((frac - 0.25).abs() < 1e-5, "got {frac}");
        assert!((px - 270.0).abs() < 1e-3, "got {px}");

        // Narrower FOV magnifies the sphere in screen space.
        let narrow = LodCamera::new([0.0, 0.0, 4.0], 45.0, 1920, 1080);
        let (frac_narrow, _) = compute_projected_screen_size(sphere, &narrow);
        assert!(frac_narrow > frac);

        // Doubling viewport height doubles pixel diameter while keeping fraction invariant.
        let uhd = LodCamera::new([0.0, 0.0, 4.0], 90.0, 3840, 2160);
        let (frac_uhd, px_uhd) = compute_projected_screen_size(sphere, &uhd);
        assert!((frac_uhd - frac).abs() < 1e-6);
        assert!((px_uhd - px * 2.0).abs() < 1e-3);
    }

    #[test]
    fn hysteresis_prevents_boundary_flip_flop() {
        let group = sample_group().with_hysteresis(0.05);
        let bounds = group.bounds;
        let mut state = LodSelectionState::default();

        // Start close -> LOD0.
        let s0 = group.select(bounds, &camera_for_screen_size(0.70, 60.0), &mut state, 0.0);
        assert_eq!(s0.level, 0);

        // Jitter across T[1] = 0.50 within ±4% (inside ±5% hysteresis band): must remain LOD0.
        for &sz in &[0.50, 0.48, 0.52, 0.49, 0.51, 0.481] {
            let sel = group.select(bounds, &camera_for_screen_size(sz, 60.0), &mut state, 0.0);
            assert_eq!(sel.level, 0, "flipped prematurely at screen_size={sz}");
        }

        // Drop below lower edge 0.50 * 0.95 = 0.475 -> transitions to LOD1.
        let to_lod1 = group.select(bounds, &camera_for_screen_size(0.47, 60.0), &mut state, 0.0);
        assert_eq!(to_lod1.level, 1);

        // Jitter back across 0.475 and 0.50 up to 0.524 (< 0.525): must stay LOD1.
        for &sz in &[0.476, 0.50, 0.52, 0.49, 0.524, 0.48] {
            let sel = group.select(bounds, &camera_for_screen_size(sz, 60.0), &mut state, 0.0);
            assert_eq!(
                sel.level, 1,
                "flip-flopped back to LOD0 at screen_size={sz}"
            );
        }

        // Cross upper edge 0.50 * 1.05 = 0.525 -> returns cleanly to LOD0.
        let back_lod0 = group.select(bounds, &camera_for_screen_size(0.53, 60.0), &mut state, 0.0);
        assert_eq!(back_lod0.level, 0);
    }

    #[test]
    fn lod_bias_and_world_doc_mesh_ref_shift_selection() {
        let group = sample_group().with_hysteresis(0.0);
        let cam = camera_for_screen_size(0.35, 60.0); // Neutral: 0.25 < 0.35 <= 0.50 -> LOD1

        let mut entity = UnifiedEntity::new(EntityId(1), "Crate");
        entity.transform = Transform::default();
        entity.world_matrix = entity.transform.local_matrix().to_cols_array_2d();
        entity.mesh = Some(MeshRef {
            lod_bias: 0.0,
            ..Default::default()
        });

        let mut st_neutral = LodSelectionState::default();
        let neutral = group.select_for_entity(&entity, &cam, &mut st_neutral, 0.0);
        assert_eq!(neutral.level, 1);

        // Positive mesh.lod_bias (+1.0) halves effective screen size (0.35 -> 0.175 <= 0.25) -> LOD2 (coarser).
        entity.mesh.as_mut().unwrap().lod_bias = 1.0;
        let mut st_coarse = LodSelectionState::default();
        let coarser = group.select_for_entity(&entity, &cam, &mut st_coarse, 0.0);
        assert_eq!(coarser.level, 2);
        assert!(coarser.effective_screen_size < neutral.effective_screen_size);

        // Negative mesh.lod_bias (-1.0) doubles effective screen size (0.35 -> 0.70 > 0.50) -> LOD0 (finer).
        entity.mesh.as_mut().unwrap().lod_bias = -1.0;
        let mut st_fine = LodSelectionState::default();
        let finer = group.select_for_entity(&entity, &cam, &mut st_fine, 0.0);
        assert_eq!(finer.level, 0);
        assert!(finer.effective_screen_size > neutral.effective_screen_size);
    }

    #[test]
    fn cross_fade_is_continuous_across_hysteresis_switch() {
        let group = sample_group()
            .with_hysteresis(0.05)
            .with_cross_fade_width(0.10);
        let bounds = group.bounds;
        let mut state = LodSelectionState::default();

        // Far from boundary: no cross-fade.
        let far = group.select(bounds, &camera_for_screen_size(0.70, 60.0), &mut state, 0.0);
        assert_eq!(far.level, 0);
        assert!(far.cross_fade.is_none());

        // Just before switching LOD0 -> LOD1 at 0.50 * 0.95 = 0.475.
        let before = group.select(
            bounds,
            &camera_for_screen_size(0.476, 60.0),
            &mut state,
            0.0,
        );
        assert_eq!(before.level, 0);
        let cf_before = before.cross_fade.expect("cross-fade active before switch");
        assert_eq!(cf_before.secondary_lod, 1);
        let lod1_weight_before = cf_before.factor;

        // Just after switching to LOD1.
        let after = group.select(
            bounds,
            &camera_for_screen_size(0.474, 60.0),
            &mut state,
            0.0,
        );
        assert_eq!(after.level, 1);
        let cf_after = after.cross_fade.expect("cross-fade active after switch");
        assert_eq!(cf_after.secondary_lod, 0);
        let lod1_weight_after = 1.0 - cf_after.factor;

        // Total visual weight of LOD1 changes smoothly across the switch (no pop).
        assert!(
            (lod1_weight_after - lod1_weight_before).abs() < 0.03,
            "before={lod1_weight_before}, after={lod1_weight_after}"
        );
    }

    #[test]
    fn forced_lod_override_pins_level_and_ignores_cull() {
        let group = sample_group()
            .with_cull_screen_size(Some(0.05))
            .with_forced_lod(Some(2));
        let bounds = group.bounds;
        let mut state = LodSelectionState::default();

        // Even at tiny screen size (normally culled), forced_lod pins LOD2.
        let sel = group.select(bounds, &camera_for_screen_size(0.01, 60.0), &mut state, 0.0);
        assert_eq!(sel.level, 2);
        assert!(sel.forced);
        assert!(!sel.culled);
        assert!(sel.cross_fade.is_none());

        // Out-of-range forced index clamps to coarsest valid level.
        let clamped_group = group.with_forced_lod(Some(99));
        let sel2 =
            clamped_group.select(bounds, &camera_for_screen_size(0.90, 60.0), &mut state, 0.0);
        assert_eq!(sel2.level, 3);
        assert!(sel2.forced);
    }

    #[test]
    fn cull_screen_size_respects_hysteresis() {
        let group = sample_group()
            .with_hysteresis(0.10)
            .with_cull_screen_size(Some(0.05));
        let bounds = group.bounds;
        let mut state = LodSelectionState::default();

        let vis = group.select(bounds, &camera_for_screen_size(0.06, 60.0), &mut state, 0.0);
        assert!(!vis.culled);
        assert_eq!(vis.level, 3);

        // Just below 0.05 but above 0.05 * 0.90 = 0.045: stays visible.
        let edge = group.select(
            bounds,
            &camera_for_screen_size(0.048, 60.0),
            &mut state,
            0.0,
        );
        assert!(!edge.culled);

        // Below 0.045: culls.
        let culled = group.select(
            bounds,
            &camera_for_screen_size(0.040, 60.0),
            &mut state,
            0.0,
        );
        assert!(culled.culled);

        // Rising back to 0.052 (<= 0.05 * 1.10 = 0.055): stays culled.
        let still_culled = group.select(
            bounds,
            &camera_for_screen_size(0.052, 60.0),
            &mut state,
            0.0,
        );
        assert!(still_culled.culled);

        // Above 0.055: becomes visible again.
        let unculled = group.select(
            bounds,
            &camera_for_screen_size(0.056, 60.0),
            &mut state,
            0.0,
        );
        assert!(!unculled.culled);
    }
}
