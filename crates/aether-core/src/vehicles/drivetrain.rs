use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{WheelState, chassis::DT};

const RPM_PER_RADIAN: f32 = 60.0 / std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VehicleInput {
    pub throttle: f32,
    pub brake: f32,
    pub steer: f32,
    pub handbrake: f32,
    /// Fraction of clutch pedal travel, from engaged (0) to disengaged (1).
    pub clutch: f32,
    /// Reverse is -1, neutral is 0 and forward gears start at 1.
    pub gear: Option<i8>,
}

impl VehicleInput {
    pub(super) fn sanitized(self) -> Self {
        fn limit(value: f32, min: f32) -> f32 {
            if value.is_finite() {
                value.clamp(min, 1.0)
            } else {
                0.0
            }
        }
        Self {
            throttle: limit(self.throttle, 0.0),
            brake: limit(self.brake, 0.0),
            steer: limit(self.steer, -1.0),
            handbrake: limit(self.handbrake, 0.0),
            clutch: limit(self.clutch, 0.0),
            gear: self.gear,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Engine {
    /// Ascending [RPM, torque in N m] pairs.
    pub torque_curve: Vec<[f32; 2]>,
    pub idle_rpm: f32,
    pub limiter_rpm: f32,
    pub inertia: f32,
    pub coast_torque: f32,
}

impl Engine {
    pub fn torque_at(&self, rpm: f32) -> f32 {
        let end = self.torque_curve.partition_point(|knot| knot[0] < rpm);
        match (
            end.checked_sub(1).and_then(|i| self.torque_curve.get(i)),
            self.torque_curve.get(end),
        ) {
            (Some(a), Some(b)) => a[1] + (b[1] - a[1]) * (rpm - a[0]) / (b[0] - a[0]),
            (Some(a), None) | (None, Some(a)) => a[1],
            (None, None) => 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gearbox {
    pub forward_ratios: Vec<f32>,
    /// Positive magnitude of the reverse ratio.
    pub reverse_ratio: f32,
    pub final_drive: f32,
    pub efficiency: f32,
    pub shift_time: f32,
    pub automatic: bool,
    pub upshift_rpm: f32,
    pub downshift_rpm: f32,
}

impl Gearbox {
    fn ratio(&self, gear: i8) -> f32 {
        (match gear {
            -1 => -self.reverse_ratio,
            0 => 0.0,
            _ => self
                .forward_ratios
                .get((gear - 1) as usize)
                .copied()
                .unwrap_or(0.0),
        }) * self.final_drive
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Drive {
    Front,
    Rear,
    All,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Differential {
    Open,
    Locked,
    LimitedSlip { bias: f32 },
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Drivetrain {
    pub engine: Engine,
    pub gearbox: Gearbox,
    pub drive: Drive,
    pub differential: Differential,
    pub clutch_capacity: f32,
    pub brake_torque: f32,
    pub handbrake_torque: f32,
    pub abs: bool,
    pub traction_control: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct PowerState {
    pub rpm: f32,
    pub gear: i8,
    pub target: i8,
    pub shift_steps: u32,
}

impl PowerState {
    pub(super) fn new(engine: &Engine) -> Self {
        Self {
            rpm: engine.idle_rpm,
            gear: 1,
            target: 1,
            shift_steps: 0,
        }
    }

    pub(super) fn tick(
        &mut self,
        power: &Drivetrain,
        input: VehicleInput,
        shaft_speed: f32,
    ) -> f32 {
        let gearbox = &power.gearbox;
        let engine = &power.engine;
        let limiter_band = (0.5 * (engine.limiter_rpm - engine.idle_rpm)).min(120.0);
        let last_gear = gearbox.forward_ratios.len() as i8;
        if self.shift_steps > 0 {
            self.shift_steps -= 1;
            if self.shift_steps == 0 {
                self.gear = self.target;
            }
        } else {
            let upshift = gearbox.upshift_rpm.min(engine.limiter_rpm - limiter_band);
            let requested = input.gear.filter(|gear| (-1..=last_gear).contains(gear));
            let target = requested.unwrap_or_else(|| {
                if gearbox.automatic && self.gear > 0 {
                    if self.rpm >= upshift && self.gear < last_gear {
                        return self.gear + 1;
                    }
                    if self.rpm <= gearbox.downshift_rpm
                        && self.gear > 1
                        && shaft_speed * gearbox.ratio(self.gear - 1) * RPM_PER_RADIAN < upshift
                    {
                        return self.gear - 1;
                    }
                }
                self.gear
            });
            if target != self.gear {
                self.target = target;
                self.shift_steps = (gearbox.shift_time / DT).ceil() as u32;
            }
        }

        let ratio = gearbox.ratio(self.gear);
        let driveline_rpm = shaft_speed * ratio * RPM_PER_RADIAN;
        let torque = engine.torque_at(self.rpm)
            * input.throttle
            * ((engine.limiter_rpm - self.rpm) / limiter_band).clamp(0.0, 1.0);
        let coasting = engine.coast_torque * (1.0 - input.throttle);
        let engagement = if gearbox.automatic && driveline_rpm < engine.idle_rpm {
            input.throttle
        } else {
            1.0
        } * (1.0 - input.clutch);
        let clutch = if self.shift_steps > 0 || ratio == 0.0 {
            0.0
        } else {
            let capacity = power.clutch_capacity * engagement;
            let coupled =
                (self.rpm - driveline_rpm) * engine.inertia / (RPM_PER_RADIAN * DT) * 0.12;
            coupled.clamp(-capacity, capacity)
        };
        self.rpm = (self.rpm + DT * RPM_PER_RADIAN * (torque - coasting - clutch) / engine.inertia)
            .clamp(engine.idle_rpm, engine.limiter_rpm);
        clutch * ratio * gearbox.efficiency
    }
}

pub(super) fn wheel_torque(
    mode: Differential,
    wheel: WheelState,
    inertia: f32,
    mean: f32,
    share: f32,
) -> f32 {
    let coupling = (mean - wheel.angular_speed) * inertia / DT;
    share
        + match mode {
            Differential::Open => 0.0,
            Differential::Locked => 0.0,
            Differential::LimitedSlip { bias } => {
                coupling.clamp(-share.abs() * bias, share.abs() * bias)
            }
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicles::VehicleDefinition;

    #[test]
    fn torque_interruption_lasts_the_quantized_shift_time() {
        let def = VehicleDefinition::from_json(
            "light-buggy.json",
            include_str!("../../../../examples/vehicles/light-buggy.json"),
        )
        .unwrap();
        let mut power = def.drivetrain;
        power.gearbox.automatic = false;
        let mut state = PowerState::new(&power.engine);
        let shift_steps = (power.gearbox.shift_time / DT).ceil() as u32;
        let input = VehicleInput {
            throttle: 1.0,
            gear: Some(2),
            ..Default::default()
        };
        for _ in 0..shift_steps {
            assert_eq!(state.tick(&power, input, 0.0), 0.0);
            assert_eq!(state.gear, 1);
        }
        assert!(state.tick(&power, input, 0.0) > 0.0);
        assert_eq!(state.gear, 2);
    }
}
