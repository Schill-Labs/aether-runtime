use crate::{codes, unit, valid_position, GiError, Mesh, Ray, MAX_COORD};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

const LIGHT_ERROR: GiError = GiError::new(
    codes::GI_LIGHTING,
    "invalid RGB energy, reflectance, light position, or material count",
);
pub(crate) const RADIANCE_LIMIT: f32 = 1.0e36;

pub(crate) fn valid_radiance(value: Vec3) -> bool {
    value.is_finite() && value.min_element() >= 0.0 && value.max_element() <= RADIANCE_LIMIT
}

/// Incoming linear RGB radiance and first-hit distance, or the trace range on a miss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSample {
    radiance: Vec3,
    distance: f32,
}

impl TraceSample {
    pub fn new(radiance: Vec3, distance: f32) -> Result<Self, GiError> {
        if !valid_radiance(radiance)
            || !distance.is_finite()
            || !(0.0..=2.0 * MAX_COORD).contains(&distance)
        {
            return Err(LIGHT_ERROR);
        }
        Ok(Self { radiance, distance })
    }

    pub fn radiance(self) -> Vec3 {
        self.radiance
    }

    pub fn distance(self) -> f32 {
        self.distance
    }

    pub(crate) fn resolved(radiance: Vec3, distance: f32) -> Self {
        Self { radiance, distance }
    }
}

/// Opaque two-sided Lambertian material in linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    albedo: Vec3,
    emission: Vec3,
}

impl Material {
    pub fn new(albedo: Vec3, emission: Vec3) -> Result<Self, GiError> {
        if !albedo.is_finite()
            || albedo.min_element() < 0.0
            || albedo.max_element() > 1.0
            || !valid_radiance(emission)
            || emission.max_element() > 1.0e20
        {
            return Err(LIGHT_ERROR);
        }
        Ok(Self { albedo, emission })
    }

    pub fn albedo(self) -> Vec3 {
        self.albedo
    }

    pub fn emission(self) -> Vec3 {
        self.emission
    }
}

/// World-space point light with RGB intensity in radiance-times-square-metres units.
#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    position: Vec3,
    intensity: Vec3,
}

impl PointLight {
    pub fn new(position: Vec3, intensity: Vec3) -> Result<Self, GiError> {
        if !valid_position(position)
            || !valid_radiance(intensity)
            || intensity.max_element() > 1.0e19
        {
            return Err(LIGHT_ERROR);
        }
        Ok(Self {
            position,
            intensity,
        })
    }
}

/// Runtime lighting inputs, replaceable independently of reference geometry.
#[derive(Debug)]
pub struct Lighting {
    environment: Vec3,
    points: Vec<PointLight>,
}

impl Lighting {
    pub fn new(environment: Vec3, points: Vec<PointLight>) -> Result<Self, GiError> {
        if !valid_radiance(environment) || environment.max_element() > 1.0e20 || points.len() > 4096
        {
            return Err(LIGHT_ERROR);
        }
        Ok(Self {
            environment,
            points,
        })
    }

    pub fn environment(&self) -> Vec3 {
        self.environment
    }
}

/// Exact reference geometry and a material per input triangle.
#[derive(Debug)]
pub struct Scene {
    pub(crate) mesh: Mesh,
    pub(crate) materials: Vec<Material>,
}

impl Scene {
    pub fn new(mesh: Mesh, materials: Vec<Material>) -> Result<Self, GiError> {
        if mesh.triangle_count() != materials.len() {
            return Err(LIGHT_ERROR);
        }
        Ok(Self { mesh, materials })
    }

    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    pub fn materials(&self) -> &[Material] {
        &self.materials
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReferenceSettings {
    /// Paths per query.
    pub samples: u32,
    /// Number of diffuse scattering events after the camera/probe ray.
    pub max_bounces: u32,
    /// Distance cap on secondary rays.
    pub max_distance: f32,
    /// Minimum geometric offset in metres.
    pub ray_bias: f32,
}

impl Default for ReferenceSettings {
    fn default() -> Self {
        Self {
            samples: 32,
            max_bounces: 3,
            max_distance: 100.0,
            ray_bias: 0.001,
        }
    }
}

/// Seeded CPU path integrator. It uses exact BVH rays and bypasses all GI caches.
#[derive(Debug)]
pub struct ReferenceIntegrator {
    settings: ReferenceSettings,
}

impl ReferenceIntegrator {
    pub fn new(settings: ReferenceSettings) -> Result<Self, GiError> {
        if !(1..=4096).contains(&settings.samples)
            || settings.max_bounces > 16
            || !settings.ray_bias.is_finite()
            || settings.ray_bias < 1.0e-6
            || !settings.max_distance.is_finite()
            || settings.max_distance <= settings.ray_bias
            || settings.max_distance > 2.0 * MAX_COORD
        {
            return Err(GiError::new(
                codes::GI_LIGHTING,
                "invalid sample count, bounce depth, ray bias, or trace distance",
            ));
        }
        Ok(Self { settings })
    }

    pub fn trace(&self, scene: &Scene, lighting: &Lighting, ray: Ray, seed: u64) -> TraceSample {
        let Some(hit) = scene.mesh.trace(ray) else {
            return TraceSample {
                radiance: lighting.environment,
                distance: ray.max,
            };
        };
        let surface = Surface {
            position: hit.position,
            normal: hit.normal,
            material: scene.materials[hit.triangle],
        };
        TraceSample {
            radiance: self.outgoing(scene, lighting, surface, seed),
            distance: hit.distance,
        }
    }

    /// Integrate incoming irradiance on a diffuse receiver, in linear RGB.
    pub fn irradiance(
        &self,
        scene: &Scene,
        lighting: &Lighting,
        position: Vec3,
        normal: Vec3,
        seed: u64,
    ) -> Result<Vec3, GiError> {
        let query_error = GiError::new(codes::GI_QUERY, "invalid irradiance position or normal");
        let normal = unit(normal)
            .filter(|_| valid_position(position))
            .ok_or(query_error)?;
        let white = Surface {
            position,
            normal,
            material: Material {
                albedo: Vec3::ONE,
                emission: Vec3::ZERO,
            },
        };
        // The receiver is an extra diffuse event before the configured path depth.
        let mut rng = Rng(seed);
        let mut indirect = glam::DVec3::ZERO;
        for _ in 0..self.settings.samples {
            let ray = self.scatter(white, &mut rng);
            indirect += self
                .path(scene, lighting, ray, &mut rng, self.settings.max_bounces)
                .as_dvec3();
        }
        Ok((self.direct(scene, lighting, white)
            + (indirect / f64::from(self.settings.samples)).as_vec3())
            * PI)
    }

    pub(crate) fn outgoing(
        &self,
        scene: &Scene,
        lighting: &Lighting,
        surface: Surface,
        seed: u64,
    ) -> Vec3 {
        let base = surface.material.emission + self.direct(scene, lighting, surface);
        if self.settings.max_bounces == 0 || surface.material.albedo == Vec3::ZERO {
            return base;
        }
        let mut rng = Rng(seed);
        let mut bounced = glam::DVec3::ZERO;
        for _ in 0..self.settings.samples {
            let ray = self.scatter(surface, &mut rng);
            bounced += self
                .path(
                    scene,
                    lighting,
                    ray,
                    &mut rng,
                    self.settings.max_bounces - 1,
                )
                .as_dvec3();
        }
        base + surface.material.albedo * (bounced / f64::from(self.settings.samples)).as_vec3()
    }

    fn path(
        &self,
        scene: &Scene,
        lighting: &Lighting,
        mut ray: Ray,
        rng: &mut Rng,
        remaining: u32,
    ) -> Vec3 {
        let mut throughput = Vec3::ONE;
        let mut radiance = Vec3::ZERO;
        for bounce in 0..=remaining {
            let Some(hit) = scene.mesh.trace(ray) else {
                radiance += throughput * lighting.environment;
                break;
            };
            let surface = Surface {
                position: hit.position,
                normal: hit.normal,
                material: scene.materials[hit.triangle],
            };
            radiance +=
                throughput * (surface.material.emission + self.direct(scene, lighting, surface));
            throughput *= surface.material.albedo;
            if bounce == remaining || throughput == Vec3::ZERO {
                break;
            }
            ray = self.scatter(surface, rng);
        }
        radiance
    }

    fn offset(&self, p: Vec3, normal: Vec3) -> Vec3 {
        // Keep the offset representable after the f32 world-space round-trip.
        let bias = self
            .settings
            .ray_bias
            .max(p.abs().max_element() * (4.0 * f32::EPSILON));
        p + normal * bias
    }

    fn scatter(&self, surface: Surface, rng: &mut Rng) -> Ray {
        let u = rng.uniform();
        let azimuth = rng.uniform() * TAU;
        let (s, c) = azimuth.sin_cos();
        let (tangent, bitangent) = surface.normal.any_orthonormal_pair();
        let direction = tangent * (c * u.sqrt())
            + bitangent * (s * u.sqrt())
            + surface.normal * (1.0 - u).sqrt();
        Ray {
            origin: self.offset(surface.position, surface.normal),
            direction: direction.normalize(),
            min: 0.0,
            max: self.settings.max_distance,
        }
    }

    pub(crate) fn direct(&self, scene: &Scene, lighting: &Lighting, surface: Surface) -> Vec3 {
        if surface.material.albedo == Vec3::ZERO {
            return Vec3::ZERO;
        }
        let mut reflected = Vec3::ZERO;
        for light in &lighting.points {
            let delta = light.position - surface.position;
            let d2 = delta.length_squared();
            if d2 <= self.settings.ray_bias * self.settings.ray_bias {
                continue;
            }
            let cosine = surface.normal.dot(delta / d2.sqrt()).max(0.0);
            if cosine == 0.0 {
                continue;
            }
            let origin = self.offset(surface.position, surface.normal);
            let to_light = light.position - origin;
            let distance = to_light.length();
            if distance <= self.settings.ray_bias {
                continue;
            }
            let shadow = Ray {
                origin,
                direction: to_light / distance,
                min: 0.0,
                max: distance - self.settings.ray_bias,
            };
            if scene.mesh.trace(shadow).is_none() {
                reflected += light.intensity * (cosine / (PI * d2));
            }
        }
        reflected * surface.material.albedo
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Surface {
    pub position: Vec3,
    pub normal: Vec3,
    pub material: Material,
}

struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 * (1.0 / 16_777_216.0)
    }
}
