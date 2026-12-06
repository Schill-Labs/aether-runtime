use crate::reference::{Surface, RADIANCE_LIMIT};
use crate::{
    codes, grid_len, unit, valid_position, GiError, Lighting, ReferenceIntegrator, Scene,
    WorldCache,
};
use glam::{DVec3, Vec2, Vec3};
use std::ops::Range;

/// Cached outgoing diffuse radiance from a projected surface card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceLookup {
    pub triangle: usize,
    pub position: Vec3,
    pub radiance: Vec3,
}

const CARD_ERROR: GiError = GiError::new(
    codes::GI_VOLUME,
    "invalid card resolution, atlas budget or update range",
);

/// CPU atlas of two-sided planar cards, indexed by input triangle.
#[derive(Debug)]
pub struct SurfaceCache<'a> {
    scene: &'a Scene,
    resolution: usize,
    atlas: Vec<Vec3>,
    valid: Vec<bool>,
}

impl<'a> SurfaceCache<'a> {
    pub fn new(scene: &'a Scene, resolution: usize) -> Result<Self, GiError> {
        if !(2..=32).contains(&resolution) {
            return Err(CARD_ERROR);
        }
        let count = scene.mesh.triangle_count();
        let len = grid_len([resolution * resolution, count, 2], 4 * 1024 * 1024)?;
        Ok(Self {
            scene,
            resolution,
            atlas: vec![Vec3::ZERO; len],
            valid: vec![false; count],
        })
    }

    pub fn resolution(&self) -> usize {
        self.resolution
    }

    /// Two x-major square layers per triangle, front first, populated by relight.
    pub fn texels(&self) -> &[Vec3] {
        &self.atlas
    }

    pub fn populated(&self) -> &[bool] {
        &self.valid
    }

    pub fn invalidate(&mut self, range: Range<usize>) -> Result<(), GiError> {
        self.valid.get_mut(range).ok_or(CARD_ERROR)?.fill(false);
        Ok(())
    }

    /// Capture diffuse outgoing radiance from the exact integrator into a range of cards.
    pub fn relight(
        &mut self,
        range: Range<usize>,
        lighting: &Lighting,
        integrator: &ReferenceIntegrator,
        seed: u64,
    ) -> Result<(), GiError> {
        self.capture(range, |scene, surface, slot| {
            integrator.outgoing(scene, lighting, surface, seed.wrapping_add(slot as u64))
        })
    }

    /// Seed cards from emission and direct light, or add one diffuse bounce from
    /// an immutable world-probe snapshot. Read back the new card atlas into the
    /// probes before the next bounce.
    pub fn relight_from_probes(
        &mut self,
        range: Range<usize>,
        lighting: &Lighting,
        integrator: &ReferenceIntegrator,
        previous: Option<&WorldCache>,
    ) -> Result<(), GiError> {
        self.capture(range, |scene, surface, _| {
            let irradiance = previous
                .and_then(|world| world.irradiance(surface.position, surface.normal))
                .unwrap_or(Vec3::ZERO);
            surface.material.emission()
                + integrator.direct(scene, lighting, surface)
                + surface.material.albedo() * (irradiance / std::f32::consts::PI)
        })
    }

    fn capture(
        &mut self,
        range: Range<usize>,
        mut shade: impl FnMut(&Scene, Surface, usize) -> Vec3,
    ) -> Result<(), GiError> {
        if self.valid.get(range.clone()).is_none() {
            return Err(CARD_ERROR);
        }
        let width = self.resolution;
        let area = width * width;
        for i in range {
            let triangle = self.scene.mesh.triangles[i];
            let material = self.scene.materials[i];
            for side in 0..2 {
                let normal = triangle.normal.as_vec3() * if side == 0 { 1.0 } else { -1.0 };
                let base = (i * 2 + side) * area;
                for texel in 0..area {
                    let u = ((texel % width) as f64 + 0.5) / width as f64;
                    let v = ((texel / width) as f64 + 0.5) / width as f64;
                    let bary = DVec3::new((1.0 - u) * (1.0 - v), u, (1.0 - u) * v);
                    let position = triangle.point(bary).as_vec3();
                    let surface = Surface {
                        position,
                        normal,
                        material,
                    };
                    let slot = base + texel;
                    self.atlas[slot] =
                        shade(self.scene, surface, slot).min(Vec3::splat(RADIANCE_LIMIT));
                }
            }
            self.valid[i] = true;
        }
        Ok(())
    }

    /// Resolve the nearest compatible card through the same BVH as the exact mesh tracer.
    pub fn lookup(&self, position: Vec3, normal: Vec3, tolerance: f32) -> Option<SurfaceLookup> {
        if !valid_position(position) || !tolerance.is_finite() || tolerance < 0.0 {
            return None;
        }
        let normal = unit(normal)?.as_dvec3();
        let (i, _, bary) =
            self.scene
                .mesh
                .closest(position.as_dvec3(), f64::from(tolerance).powi(2), |i| {
                    // Search geometry even when the nearest card has not been relit.
                    self.scene.mesh.triangles[i].normal.dot(normal).abs() >= 0.5
                })?;
        if !self.valid[i] {
            return None;
        }
        let triangle = self.scene.mesh.triangles[i];
        let side = usize::from(triangle.normal.dot(normal) < 0.0);
        let uv = Vec2::new(
            bary.y as f32,
            if bary.y < 1.0 {
                (bary.z / (1.0 - bary.y)) as f32
            } else {
                0.5
            },
        );
        let n = self.resolution;
        let grid =
            (uv * n as f32 - Vec2::splat(0.5)).clamp(Vec2::ZERO, Vec2::splat((n - 1) as f32));
        let lo = grid.floor().as_uvec2();
        let hi = (lo + 1).min(glam::UVec2::splat((n - 1) as u32));
        let f = grid - lo.as_vec2();
        let base = (i * 2 + side) * n * n;
        let at = |x: u32, y: u32| self.atlas[base + y as usize * n + x as usize];
        let a = at(lo.x, lo.y).lerp(at(hi.x, lo.y), f.x);
        let b = at(lo.x, hi.y).lerp(at(hi.x, hi.y), f.x);
        Some(SurfaceLookup {
            triangle: i,
            position: triangle.point(bary).as_vec3(),
            radiance: a.lerp(b, f.y),
        })
    }
}
