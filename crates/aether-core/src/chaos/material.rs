//! Fracture material presets and the behaviour model each one selects.

use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialPreset {
    #[default]
    Concrete,
    Brick,
    Wood,
    Glass,
    Metal,
}

impl MaterialPreset {
    pub const ALL: [Self; 5] = [Self::Concrete, Self::Brick, Self::Wood, Self::Glass, Self::Metal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Concrete => "concrete",
            Self::Brick => "brick",
            Self::Wood => "wood",
            Self::Glass => "glass",
            Self::Metal => "metal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "concrete" | "stone" => Some(Self::Concrete),
            "brick" => Some(Self::Brick),
            "wood" => Some(Self::Wood),
            "glass" => Some(Self::Glass),
            "metal" | "steel" => Some(Self::Metal),
            _ => None,
        }
    }

    pub fn id(self) -> u8 {
        match self {
            Self::Concrete => 0,
            Self::Brick => 1,
            Self::Wood => 2,
            Self::Glass => 3,
            Self::Metal => 4,
        }
    }

    pub fn params(self) -> MaterialParams {
        match self {
            Self::Concrete => MaterialParams {
                preset: self,
                density: 2400.0,
                bond_strength: 4000.0,
                restitution: 0.15,
                friction: 0.7,
                behavior: FractureBehavior::Brittle,
                propagation: 0.10,
                propagation_hops: 1,
                yield_fraction: 1.0,
                plastic_limit: 0.0,
                chunk_break_speed: 4.0,
                grain_axis: Vec3::Y,
            },
            Self::Brick => MaterialParams {
                preset: self,
                density: 1900.0,
                bond_strength: 2500.0,
                restitution: 0.12,
                friction: 0.75,
                behavior: FractureBehavior::Brittle,
                propagation: 0.08,
                propagation_hops: 1,
                yield_fraction: 1.0,
                plastic_limit: 0.0,
                chunk_break_speed: 3.0,
                grain_axis: Vec3::Y,
            },
            Self::Wood => MaterialParams {
                preset: self,
                density: 650.0,
                bond_strength: 2200.0,
                restitution: 0.30,
                friction: 0.55,
                behavior: FractureBehavior::Grain,
                propagation: 0.35,
                propagation_hops: 2,
                yield_fraction: 1.0,
                plastic_limit: 0.0,
                chunk_break_speed: 6.0,
                grain_axis: Vec3::Y,
            },
            Self::Glass => MaterialParams {
                preset: self,
                density: 2500.0,
                bond_strength: 400.0,
                restitution: 0.25,
                friction: 0.3,
                behavior: FractureBehavior::Radial,
                propagation: 0.60,
                propagation_hops: 3,
                yield_fraction: 1.0,
                plastic_limit: 0.0,
                chunk_break_speed: 1.2,
                grain_axis: Vec3::Y,
            },
            Self::Metal => MaterialParams {
                preset: self,
                density: 7850.0,
                bond_strength: 9000.0,
                restitution: 0.30,
                friction: 0.45,
                behavior: FractureBehavior::Ductile,
                propagation: 0.05,
                propagation_hops: 1,
                yield_fraction: 0.35,
                plastic_limit: 1.0,
                chunk_break_speed: 12.0,
                grain_axis: Vec3::Y,
            },
        }
    }
}

/// How a bond reacts to accumulated damage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FractureBehavior {
    /// Breaks when damage reaches capacity; modest neighbour weakening.
    Brittle,
    /// Brittle, and a break pushes a large share of its released strain into neighbours
    /// over several hops, so cracks run outward from the impact (glass).
    Radial,
    /// Capacity depends on the bond face orientation relative to the grain axis: faces
    /// parallel to the fibres are weak, and propagation prefers them (splintering).
    Grain,
    /// Damage past the yield fraction becomes permanent plastic strain; the bond only
    /// breaks when plastic strain reaches its limit (bends before breaking).
    Ductile,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MaterialParams {
    pub preset: MaterialPreset,
    /// kg / m^3
    pub density: f32,
    /// Bond capacity per unit face area, in N*s / m^2 (impulse the face survives).
    pub bond_strength: f32,
    pub restitution: f32,
    pub friction: f32,
    pub behavior: FractureBehavior,
    /// Fraction of a broken bond's capacity pushed into each adjacent bond.
    pub propagation: f32,
    pub propagation_hops: u8,
    /// Damage fraction above which ductile bonds accumulate plastic strain.
    pub yield_fraction: f32,
    pub plastic_limit: f32,
    /// Chunk (cluster) bodies split into children when an impact changes their speed by
    /// more than this (m/s).
    pub chunk_break_speed: f32,
    pub grain_axis: Vec3,
}

impl MaterialParams {
    /// Orientation factor on bond capacity for a bond face with outward normal `n`.
    pub fn orientation_factor(&self, n: Vec3) -> f32 {
        match self.behavior {
            FractureBehavior::Grain => {
                let along = n.dot(self.grain_axis.normalize_or_zero()).abs();
                // Faces whose normal is across the grain (|n.g| ~ 0) split between fibres.
                0.25 + 0.75 * along
            }
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_distinct_behaviour() {
        let mut kinds = std::collections::HashSet::new();
        for p in MaterialPreset::ALL {
            let m = p.params();
            assert!(m.density > 0.0 && m.bond_strength > 0.0);
            kinds.insert(format!("{:?}", m.behavior));
            assert_eq!(MaterialPreset::parse(p.label()), Some(p));
        }
        assert_eq!(kinds.len(), 4, "brittle/radial/grain/ductile all present");
        let wood = MaterialPreset::Wood.params();
        assert!(wood.orientation_factor(Vec3::X) < wood.orientation_factor(Vec3::Y));
    }
}
