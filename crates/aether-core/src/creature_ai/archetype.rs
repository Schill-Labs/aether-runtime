//! Validated data contract for creature definitions.

use super::perception::Senses;
use crate::nav::sectors::AgentClass;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub const EXAMPLE_ARCHETYPES: &str = include_str!("../../assets/ai/archetypes.json");

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub walk_speed: f32,
    pub trot_speed: f32,
    pub run_speed: f32,
    pub turn_degrees_per_second: f32,
    pub leap_arc_height: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackTuning {
    pub min_size: usize,
    pub max_size: usize,
    pub circle_radius: f32,
    pub rush_distance: f32,
    pub encircle_seconds: f32,
    pub windup_seconds: f32,
    pub attack_range: f32,
    pub attack_interval: f32,
    pub morale_break: f32,
    pub regroup_seconds: f32,
    pub flee_distance: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archetype {
    pub id: String,
    pub health: f32,
    pub navigation: AgentClass,
    pub movement: Movement,
    pub senses: Senses,
    pub pack: PackTuning,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    archetypes: Vec<Archetype>,
}

#[derive(Debug)]
pub enum DefinitionError {
    Json(serde_json::Error),
    UnsupportedVersion(u32),
    Empty,
    Invalid { id: String, group: &'static str },
    Duplicate(String),
}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => error.fmt(f),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported creature definition version {version}")
            }
            Self::Empty => write!(f, "no creature archetypes"),
            Self::Invalid { id, group } => {
                write!(f, "invalid {group} for creature archetype {id:?}")
            }
            Self::Duplicate(id) => write!(f, "duplicate creature archetype {id:?}"),
        }
    }
}

impl std::error::Error for DefinitionError {}

pub fn load_archetypes(json: &str) -> Result<BTreeMap<String, Archetype>, DefinitionError> {
    let file: File = serde_json::from_str(json).map_err(DefinitionError::Json)?;
    if file.version != 1 {
        return Err(DefinitionError::UnsupportedVersion(file.version));
    }
    if file.archetypes.is_empty() {
        return Err(DefinitionError::Empty);
    }
    let mut values = BTreeMap::new();
    for value in file.archetypes {
        value.validate()?;
        let id = value.id.clone();
        if values.insert(id.clone(), value).is_some() {
            return Err(DefinitionError::Duplicate(id));
        }
    }
    Ok(values)
}

impl Archetype {
    pub fn validate(&self) -> Result<(), DefinitionError> {
        let invalid = |group| {
            Err(DefinitionError::Invalid {
                id: self.id.clone(),
                group,
            })
        };
        if self.id.is_empty()
            || !self
                .id
                .bytes()
                .all(|v| v.is_ascii_lowercase() || v.is_ascii_digit() || v == b'_')
        {
            return invalid("id");
        }
        if !positive(self.health) || !self.navigation.is_valid() {
            return invalid("health or navigation");
        }
        let m = self.movement;
        if ![
            m.walk_speed,
            m.trot_speed,
            m.run_speed,
            m.turn_degrees_per_second,
        ]
        .into_iter()
        .all(positive)
            || m.walk_speed > m.trot_speed
            || m.trot_speed > m.run_speed
            || !nonnegative(m.leap_arc_height)
        {
            return invalid("movement");
        }
        let s = self.senses;
        if !nonnegative(s.night_range)
            || !nonnegative(s.day_range)
            || !nonnegative(s.storm_range)
            || !(1.0..=360.0).contains(&s.fov_degrees)
            || !positive(s.reaction_seconds)
            || !nonnegative(s.hearing_multiplier)
            || !positive(s.decay_per_second)
        {
            return invalid("senses");
        }
        let p = self.pack;
        if !(1..=5).contains(&p.min_size)
            || !(p.min_size..=5).contains(&p.max_size)
            || ![
                p.circle_radius,
                p.rush_distance,
                p.attack_range,
                p.attack_interval,
                p.regroup_seconds,
                p.flee_distance,
            ]
            .into_iter()
            .all(positive)
            || !positive(p.encircle_seconds)
            || !nonnegative(p.windup_seconds)
            || !(0.0..=1.0).contains(&p.morale_break)
            || p.attack_range > p.rush_distance
            || p.rush_distance > p.circle_radius
        {
            return invalid("pack");
        }
        Ok(())
    }
}

fn positive(n: f32) -> bool {
    n.is_finite() && n > 0.0
}

fn nonnegative(n: f32) -> bool {
    n.is_finite() && n >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_load_and_invalid_definitions_fail() {
        let values = load_archetypes(EXAMPLE_ARCHETYPES).unwrap();
        assert_eq!(values["example_quadruped"].pack.min_size, 3);
        let mut data: serde_json::Value = serde_json::from_str(EXAMPLE_ARCHETYPES).unwrap();
        let creature = data["archetypes"][0].clone();
        data["archetypes"].as_array_mut().unwrap().push(creature);
        assert!(matches!(
            load_archetypes(&data.to_string()),
            Err(DefinitionError::Duplicate(_))
        ));
        data["archetypes"].as_array_mut().unwrap().pop();
        data["archetypes"][0]["pack"]["max_size"] = 6.into();
        assert!(matches!(
            load_archetypes(&data.to_string()),
            Err(DefinitionError::Invalid { group: "pack", .. })
        ));
        data["archetypes"][0]["senses"]["typo"] = true.into();
        assert!(matches!(
            load_archetypes(&data.to_string()),
            Err(DefinitionError::Json(_))
        ));
    }
}
