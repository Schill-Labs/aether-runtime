//! Sight and sound memory, independent of weather and physics implementations.

use crate::world_doc::EntityId;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Maximum clear viewing distance in metres along the segment. Return zero for an opaque wall.
pub trait VisibilityProvider {
    fn visibility_between(&self, a: Vec3, b: Vec3) -> f32;
    /// Ambient light at the observer, in the range 0 (dark) to 1 (daylight).
    fn light_level(&self, p: Vec3) -> f32;
    /// Optional local weather severity, from 0 (clear) to 1 (full storm).
    fn storm_intensity(&self, _p: Vec3) -> f32 {
        0.0
    }
}

pub trait SoundOcclusion {
    /// Multiplier on audible radius, from 0 (blocked) to 1 (unobstructed).
    fn sound_transmission(&self, source: Vec3, listener: Vec3) -> f32;
}

#[derive(Default)]
pub struct ClearSenses;

impl VisibilityProvider for ClearSenses {
    fn visibility_between(&self, _: Vec3, _: Vec3) -> f32 {
        f32::INFINITY
    }

    fn light_level(&self, _: Vec3) -> f32 {
        1.0
    }
}

impl SoundOcclusion for ClearSenses {
    fn sound_transmission(&self, _: Vec3, _: Vec3) -> f32 {
        1.0
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Senses {
    pub day_range: f32,
    pub night_range: f32,
    pub storm_range: f32,
    pub fov_degrees: f32,
    pub reaction_seconds: f32,
    pub hearing_multiplier: f32,
    pub decay_per_second: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SightTarget {
    pub entity: EntityId,
    pub position: Vec3,
    /// Exposure multiplier supplied by gameplay, e.g. for a crouching target.
    pub exposure: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    Movement,
    Suppressed,
    Impulse,
}

#[derive(Clone, Copy, Debug)]
pub struct NoiseEvent {
    pub source: EntityId,
    pub position: Vec3,
    /// Radius in metres after applying emitter and surface factors.
    pub radius: f32,
    pub kind: NoiseKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Awareness {
    #[default]
    Unaware,
    Suspicious,
    Searching,
    Alerted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub awareness: f32,
    pub state: Awareness,
    pub last_known_position: Vec3,
    pub seen: bool,
    pub heard: bool,
}

#[derive(Default)]
pub struct Perception {
    memories: BTreeMap<EntityId, Memory>,
}

pub struct Observations<'a> {
    pub origin: Vec3,
    pub forward: Vec3,
    pub targets: &'a [SightTarget],
    /// New events since the previous sampling step.
    pub noises: &'a [NoiseEvent],
}

impl Perception {
    pub fn memory(&self, entity: EntityId) -> Memory {
        self.memories.get(&entity).copied().unwrap_or_default()
    }

    pub fn strongest(&self) -> Option<(EntityId, Memory)> {
        self.memories
            .iter()
            .max_by(|(a_id, a), (b_id, b)| {
                a.awareness
                    .total_cmp(&b.awareness)
                    .then_with(|| b_id.cmp(a_id))
            })
            .map(|(&id, &memory)| (id, memory))
    }

    pub fn step(
        &mut self,
        dt: f32,
        senses: Senses,
        input: Observations<'_>,
        world: &(impl VisibilityProvider + SoundOcclusion + ?Sized),
    ) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for memory in self.memories.values_mut() {
            memory.seen = false;
            memory.heard = false;
        }

        let light = world.light_level(input.origin).clamp(0.0, 1.0);
        let dry_range = senses.night_range + light * (senses.day_range - senses.night_range);
        let storm = world.storm_intensity(input.origin).clamp(0.0, 1.0);
        let sight = dry_range + storm * (senses.storm_range.min(dry_range) - dry_range);
        let forward = input.forward.normalize_or_zero();
        let cone = (senses.fov_degrees * 0.5).to_radians().cos();
        for target in input.targets {
            let delta = target.position - input.origin;
            let distance = delta.length();
            if distance > 0.0 && forward.dot(delta / distance) < cone {
                continue;
            }
            let clear_range = world.visibility_between(input.origin, target.position);
            let range = sight.min(clear_range);
            if !(clear_range > 0.0 && range > 0.0 && distance <= range && target.exposure > 0.0) {
                continue;
            }
            let ratio = (1.0 - distance / range).max(0.2) * target.exposure;
            let memory = self.memories.entry(target.entity).or_default();
            memory.seen = true;
            memory.last_known_position = target.position;
            memory.awareness += 100.0 * dt * ratio / senses.reaction_seconds.max(0.01);
        }

        for event in input.noises {
            let hearing = match event.kind {
                NoiseKind::Suppressed => senses.hearing_multiplier.min(1.0),
                _ => senses.hearing_multiplier,
            };
            let radius = event.radius
                * hearing
                * world
                    .sound_transmission(event.position, input.origin)
                    .clamp(0.0, 1.0);
            if !(radius > 0.0 && input.origin.distance(event.position) <= radius) {
                continue;
            }
            let memory = self.memories.entry(event.source).or_default();
            memory.heard = true;
            if !memory.seen {
                memory.last_known_position = event.position;
            }
            memory.awareness += match event.kind {
                NoiseKind::Movement => 20.0,
                NoiseKind::Suppressed => 30.0,
                NoiseKind::Impulse => 100.0,
            };
        }

        self.memories.retain(|_, memory| {
            let previous = memory.state;
            if !memory.seen && !memory.heard {
                memory.awareness -= senses.decay_per_second * dt;
            }
            memory.awareness = memory.awareness.clamp(0.0, 100.0);
            memory.state = match memory.awareness {
                0.0 => Awareness::Unaware,
                n if n >= 100.0 || (memory.seen && previous == Awareness::Alerted) => {
                    Awareness::Alerted
                }
                _ if matches!(previous, Awareness::Alerted | Awareness::Searching) => {
                    Awareness::Searching
                }
                _ => Awareness::Suspicious,
            };
            memory.state != Awareness::Unaware
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Environment {
        light: f32,
        sight: f32,
        sound: f32,
        storm: f32,
    }

    impl VisibilityProvider for Environment {
        fn visibility_between(&self, _: Vec3, _: Vec3) -> f32 {
            self.sight
        }
        fn light_level(&self, _: Vec3) -> f32 {
            self.light
        }
        fn storm_intensity(&self, _: Vec3) -> f32 {
            self.storm
        }
    }

    impl SoundOcclusion for Environment {
        fn sound_transmission(&self, _: Vec3, _: Vec3) -> f32 {
            self.sound
        }
    }

    const SENSES: Senses = Senses {
        day_range: 20.0,
        night_range: 5.0,
        storm_range: 4.0,
        fov_degrees: 100.0,
        reaction_seconds: 1.0,
        hearing_multiplier: 1.0,
        decay_per_second: 25.0,
    };
    const TARGET: EntityId = EntityId(7);

    #[test]
    fn sight_requires_light_clearance_and_cone_then_memory_decays() {
        let target = SightTarget {
            entity: TARGET,
            position: Vec3::X * 10.0,
            exposure: 1.0,
        };
        let mut perception = Perception::default();
        let mut sample = |light, sight, forward, dt| {
            perception.step(
                dt,
                SENSES,
                Observations {
                    origin: Vec3::ZERO,
                    forward,
                    targets: &[target],
                    noises: &[],
                },
                &Environment {
                    light,
                    sight,
                    sound: 1.0,
                    storm: 0.0,
                },
            );
            perception.memory(TARGET)
        };
        assert_eq!(sample(0.0, 100.0, Vec3::X, 1.0).state, Awareness::Unaware);
        assert_eq!(sample(1.0, 8.0, Vec3::X, 1.0).state, Awareness::Unaware);
        assert_eq!(sample(1.0, 100.0, -Vec3::X, 1.0).state, Awareness::Unaware);
        assert_eq!(
            sample(1.0, 100.0, Vec3::X, 1.0).state,
            Awareness::Suspicious
        );
        assert_eq!(sample(1.0, 100.0, Vec3::X, 1.0).state, Awareness::Alerted);
        let memory = sample(1.0, 0.0, Vec3::X, 1.0);
        assert_eq!(memory.state, Awareness::Searching);
        assert_eq!(memory.last_known_position, target.position);
        assert_eq!(sample(1.0, 0.0, Vec3::X, 3.0), Memory::default());
    }

    #[test]
    fn storm_can_shorten_a_class_range_even_on_a_bright_day() {
        let mut perception = Perception::default();
        perception.step(
            1.0,
            SENSES,
            Observations {
                origin: Vec3::ZERO,
                forward: Vec3::X,
                targets: &[SightTarget {
                    entity: TARGET,
                    position: Vec3::X * 10.0,
                    exposure: 1.0,
                }],
                noises: &[],
            },
            &Environment {
                light: 1.0,
                sight: 100.0,
                sound: 1.0,
                storm: 1.0,
            },
        );
        assert_eq!(perception.memory(TARGET), Memory::default());
    }

    #[test]
    fn walls_shrink_noise_radius_and_noise_kind_controls_awareness() {
        let mut perception = Perception::default();
        let mut hear = |sound, kind| {
            let event = NoiseEvent {
                source: TARGET,
                position: Vec3::X * 6.0,
                radius: 10.0,
                kind,
            };
            perception.step(
                1.0,
                SENSES,
                Observations {
                    origin: Vec3::ZERO,
                    forward: -Vec3::X,
                    targets: &[],
                    noises: &[event],
                },
                &Environment {
                    light: 0.0,
                    sight: 0.0,
                    sound,
                    storm: 0.0,
                },
            );
            perception.memory(TARGET)
        };
        assert!(!hear(0.5, NoiseKind::Impulse).heard);
        let memory = hear(0.7, NoiseKind::Suppressed);
        assert_eq!(memory.awareness, 30.0);
        assert_eq!(memory.last_known_position, Vec3::X * 6.0);
        assert_eq!(hear(0.7, NoiseKind::Impulse).state, Awareness::Alerted);
    }
}
