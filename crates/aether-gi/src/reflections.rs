use crate::{
    GlobalSdf, Lighting, Ray, ScreenBuffer, ScreenTrace, SdfTrace, SurfaceCache, TraceSample,
    WorldCache,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReflectionSource {
    Screen,
    Offscreen,
    SurfaceCard,
    WorldProbe,
    Environment,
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
        let mut distance = ray.max;
        if let Some((sdf, cards, steps)) = self.software {
            if let SdfTrace::Hit(hit) = sdf.trace(ray, steps) {
                distance = hit.distance;
                if let Some(card) = cards.lookup(hit.position, hit.normal, hit.tolerance) {
                    let sample = TraceSample::new(card.radiance, distance)
                        .expect("validated card energy and ray");
                    return Reflection {
                        sample,
                        source: ReflectionSource::SurfaceCard,
                    };
                }
            }
        }
        if let Some(radiance) = self
            .world
            .and_then(|world| world.radiance(ray.origin, ray.direction))
        {
            let sample = TraceSample::new(radiance, distance)
                .expect("filtered probe energy and validated ray");
            return Reflection {
                sample,
                source: ReflectionSource::WorldProbe,
            };
        }
        let sample = TraceSample::new(self.lighting.environment(), distance)
            .expect("validated lighting and ray");
        Reflection {
            sample,
            source: ReflectionSource::Environment,
        }
    }
}
