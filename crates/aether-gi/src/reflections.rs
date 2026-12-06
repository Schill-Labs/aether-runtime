use crate::{
    GlobalSdf, Lighting, Ray, ScreenBuffer, ScreenTrace, SdfTrace, SurfaceCache, TraceSample,
    WorldCache,
};
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReflectionSource {
    Screen,
    Offscreen,
    SurfaceCard,
    WorldProbe,
    Environment,
    /// Geometry occluded the ray, but no cache covered its radiance.
    UnlitSurface,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflection {
    pub sample: TraceSample,
    pub source: ReflectionSource,
}

/// Ordered incident-radiance sources for a caller-supplied specular or gather ray.
pub struct ReflectionSources<'a> {
    pub screen: Option<(&'a ScreenBuffer, ScreenTrace)>,
    pub software: Option<(&'a GlobalSdf, &'a SurfaceCache<'a>, u32)>,
    pub world: Option<&'a WorldCache>,
    pub lighting: &'a Lighting,
}

impl ReflectionSources<'_> {
    /// Resolve screen, external offscreen tracing, SDF + card, world probe, then sky.
    /// The offscreen callback can expose hardware ray queries or the exact CPU reference.
    pub fn resolve(
        &self,
        ray: Ray,
        offscreen: impl FnOnce(Ray) -> Option<TraceSample>,
    ) -> Reflection {
        if let Some(sample) = self
            .screen
            .and_then(|(view, settings)| view.trace(ray, settings))
        {
            return Reflection {
                sample,
                source: ReflectionSource::Screen,
            };
        }
        if let Some(sample) =
            offscreen(ray).filter(|hit| (ray.min..=ray.max).contains(&hit.distance()))
        {
            return Reflection {
                sample,
                source: ReflectionSource::Offscreen,
            };
        }
        let mut occluder = None;
        if let Some((sdf, cards, steps)) = self.software {
            if let SdfTrace::Hit(hit) = sdf.trace(ray, steps) {
                occluder = Some(hit.distance);
                if let Some(card) = cards.lookup(hit.position, hit.normal, hit.tolerance) {
                    return Reflection {
                        sample: TraceSample::resolved(card.radiance, hit.distance),
                        source: ReflectionSource::SurfaceCard,
                    };
                }
            }
        }
        if let Some(radiance) = self
            .world
            .and_then(|world| world.radiance(ray.origin, ray.direction))
        {
            return Reflection {
                sample: TraceSample::resolved(radiance, occluder.unwrap_or(ray.max)),
                source: ReflectionSource::WorldProbe,
            };
        }
        if let Some(distance) = occluder {
            return Reflection {
                sample: TraceSample::resolved(Vec3::ZERO, distance),
                source: ReflectionSource::UnlitSurface,
            };
        }
        Reflection {
            sample: TraceSample::resolved(self.lighting.environment(), ray.max),
            source: ReflectionSource::Environment,
        }
    }
}
