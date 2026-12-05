use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MagicFormula {
    #[schemars(range(min = 0.01, max = 100))]
    pub stiffness: f32,
    #[schemars(range(min = 0.1, max = 2))]
    pub shape: f32,
    #[schemars(range(min = 0.01, max = 5))]
    pub peak: f32,
    #[schemars(range(min = -3, max = 1))]
    pub curvature: f32,
}

impl MagicFormula {
    fn normalized_force(self, slip: f32) -> f32 {
        let x = self.stiffness * slip;
        (self.shape * (x - self.curvature * (x - x.atan())).atan()).sin()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TyreDefinition {
    pub longitudinal: MagicFormula,
    pub lateral: MagicFormula,
    #[schemars(range(min = 1, max = 10000000.0))]
    pub reference_load: f32,
    #[schemars(range(min = 0.1, max = 1))]
    pub load_exponent: f32,
    #[schemars(range(min = 0, max = 0.4))]
    pub rolling_resistance: f32,
}

/// Stable material numbers for the built-in surface table. Custom worlds can
/// override any ID by supplying a matching entry in the definition.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    #[schemars(range(min = 0, max = 4294967295.0))]
    pub id: u32,
    #[schemars(range(min = 0, max = 5))]
    pub grip: f32,
    #[schemars(range(min = 0, max = 10))]
    pub rolling_multiplier: f32,
}

impl Surface {
    pub const ASPHALT: u32 = 0;
    pub const DIRT: u32 = 1;
    pub const MUD: u32 = 2;
    pub const ICE: u32 = 3;
    pub const GRASS: u32 = 4;
    pub const WET_ASPHALT: u32 = 5;
    pub const WET_DIRT: u32 = 6;
    pub const WET_GRASS: u32 = 7;

    pub(super) fn lookup(overrides: &[Self], id: u32) -> Self {
        overrides
            .iter()
            .find(|surface| surface.id == id)
            .copied()
            .unwrap_or_else(|| {
                let (grip, rolling_multiplier) = match id {
                    Self::DIRT => (0.68, 2.0),
                    Self::MUD => (0.43, 5.0),
                    Self::ICE => (0.15, 0.6),
                    Self::GRASS => (0.57, 3.0),
                    Self::WET_ASPHALT => (0.72, 1.1),
                    Self::WET_DIRT => (0.53, 3.1),
                    Self::WET_GRASS => (0.37, 3.8),
                    _ => (1.0, 1.0),
                };
                Self {
                    id,
                    grip,
                    rolling_multiplier,
                }
            })
    }
}

/// A common low-speed denominator preserves the sign of slip in reverse and
/// keeps the zero-speed equilibrium continuous.
pub(super) fn slips(tread_speed: f32, forward: f32, sideways: f32) -> (f32, f32) {
    (
        (tread_speed - forward) / forward.abs().max(1.5),
        -sideways.atan2(forward.abs().max(1.5)),
    )
}

impl TyreDefinition {
    pub(super) fn grip(&self, load: f32, surface: Surface) -> f32 {
        self.reference_load * (load / self.reference_load).powf(self.load_exponent) * surface.grip
    }

    pub(super) fn force(&self, load: f32, surface: Surface, slip: (f32, f32)) -> (f32, f32) {
        let x = self.longitudinal.normalized_force(slip.0);
        let y = self.lateral.normalized_force(slip.1);
        let factor = self.grip(load, surface) / x.hypot(y).max(1.0);
        (
            x * factor * self.longitudinal.peak,
            y * factor * self.lateral.peak,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_force_consumes_one_friction_budget() {
        let curve = MagicFormula {
            stiffness: 10.0,
            shape: 1.5,
            peak: 1.0,
            curvature: 0.8,
        };
        let tyre = TyreDefinition {
            longitudinal: curve,
            lateral: curve,
            reference_load: 1000.0,
            load_exponent: 0.9,
            rolling_resistance: 0.01,
        };
        let road = Surface::lookup(&[], Surface::ASPHALT);
        let ice = Surface::lookup(&[], Surface::ICE);
        let (x, y) = tyre.force(1000.0, road, (0.2, -0.2));
        assert!(x > 500.0 && y < -500.0 && x.hypot(y) <= 1000.01);
        assert!(tyre.force(1000.0, ice, (0.2, -0.2)).0 < x * 0.2);
        assert!(tyre.force(2000.0, road, (0.2, -0.2)).0 < x * 2.0);
        assert_eq!(tyre.force(1000.0, road, slips(0.0, 0.0, 0.0)), (0.0, 0.0));
    }
}
