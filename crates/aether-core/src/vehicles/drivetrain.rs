use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{chassis::DT, WheelState};

/// Minimum time between engaging a gear and starting another shift.
pub const MIN_GEAR_TIME_S: f32 = 0.35;
pub(super) const MIN_GEAR_STEPS: u32 = (MIN_GEAR_TIME_S / DT).ceil() as u32;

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
    /// RPM knots must be at least 0.01 RPM apart in ascending order and no greater than limiter_rpm.
    /// Ascending [RPM, torque in N m] pairs.
    #[serde(deserialize_with = "super::definition::read_torque_curve")]
    #[schemars(length(min = 2, max = 256))]
    pub torque_curve: Vec<[f32; 2]>,
    #[schemars(range(min = 100, max = 10000.0))]
    pub idle_rpm: f32,
    /// Must be at least 100 RPM above idle_rpm.
    #[schemars(range(min = 200, max = 30000.0))]
    pub limiter_rpm: f32,
    #[schemars(range(min = 0.01, max = 100))]
    pub inertia: f32,
    #[schemars(range(min = 0, max = 10000.0))]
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
    /// Ratios are ordered from largest to smallest, with equality allowed.
    #[serde(deserialize_with = "super::definition::read_forward_ratios")]
    #[schemars(length(min = 1, max = 16))]
    pub forward_ratios: Vec<f32>,
    /// Positive magnitude of the reverse ratio.
    #[schemars(range(min = 0.1, max = 30))]
    pub reverse_ratio: f32,
    #[schemars(range(min = 0.1, max = 30))]
    pub final_drive: f32,
    #[schemars(range(min = 0.1, max = 1))]
    pub efficiency: f32,
    #[schemars(range(min = 0.005, max = 5))]
    pub shift_time: f32,
    pub automatic: bool,
    /// Must be between idle_rpm plus 1 and limiter_rpm.
    #[schemars(range(min = 101, max = 30000.0))]
    pub upshift_rpm: f32,
    /// Must be between idle_rpm and upshift_rpm minus 1.
    #[schemars(range(min = 100, max = 29999))]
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
    LimitedSlip {
        #[schemars(range(min = 0, max = 1))]
        bias: f32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Drivetrain {
    pub engine: Engine,
    pub gearbox: Gearbox,
    pub drive: Drive,
    pub differential: Differential,
    #[schemars(range(min = 0, max = 100000.0))]
    pub clutch_capacity: f32,
    #[schemars(range(min = 0, max = 1000000.0))]
    pub brake_torque: f32,
    #[schemars(range(min = 0, max = 1000000.0))]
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
    #[serde(default)]
    pub dwell_steps: u32,
}

impl Drivetrain {
    pub fn automatic_upshift_rpm(&self) -> f32 {
        // Leave headroom for limiter taper and the clutch slip needed to transmit torque.
        let headroom = (0.5 * (self.engine.limiter_rpm - self.engine.idle_rpm)).min(300.0);
        self.gearbox
            .upshift_rpm
            .min(self.engine.limiter_rpm - headroom)
            .max(self.gearbox.downshift_rpm)
    }
}

impl PowerState {
    pub(super) fn new(engine: &Engine) -> Self {
        Self {
            rpm: engine.idle_rpm,
            gear: 1,
            target: 1,
            shift_steps: 0,
            dwell_steps: 0,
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
                self.dwell_steps = MIN_GEAR_STEPS;
            }
        } else {
            self.dwell_steps = self.dwell_steps.saturating_sub(1);
            let upshift = power.automatic_upshift_rpm();
            let requested = input.gear.filter(|gear| (-1..=last_gear).contains(gear));
            let target = requested.unwrap_or_else(|| {
                if gearbox.automatic && self.gear > 0 {
                    let rpm = shaft_speed * gearbox.ratio(self.gear) * RPM_PER_RADIAN;
                    if rpm >= upshift
                        && self.gear < last_gear
                        && shaft_speed * gearbox.ratio(self.gear + 1) * RPM_PER_RADIAN
                            >= gearbox.downshift_rpm
                    {
                        return self.gear + 1;
                    }
                    if rpm <= gearbox.downshift_rpm
                        && self.gear > 1
                        && shaft_speed * gearbox.ratio(self.gear - 1) * RPM_PER_RADIAN < upshift
                    {
                        return self.gear - 1;
                    }
                }
                self.gear
            });
            if self.dwell_steps == 0 && target != self.gear {
                self.target = target;
                self.shift_steps = (gearbox.shift_time / DT).ceil() as u32;
            }
        }

        let ratio = gearbox.ratio(self.gear);
        let driveline_rpm = shaft_speed * ratio * RPM_PER_RADIAN;
        let throttle = if self.shift_steps > 0 {
            0.0
        } else {
            input.throttle
        };
        let torque = engine.torque_at(self.rpm)
            * throttle
            * ((engine.limiter_rpm - self.rpm) / limiter_band).clamp(0.0, 1.0);
        let coasting = engine.coast_torque * (1.0 - throttle);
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
            // Spending more than this would let the idle clamp supply torque to the wheels.
            let above_idle = (self.rpm - engine.idle_rpm) * engine.inertia / (RPM_PER_RADIAN * DT);
            let available = (torque - coasting + above_idle).max(0.0);
            coupled.clamp(-capacity, capacity.min(available))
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
    fn automatic_shift_uses_shaft_speed_and_respects_dwell() {
        let power = VehicleDefinition::from_json(
            "light-buggy.json",
            include_str!("../../../../examples/vehicles/light-buggy.json"),
        )
        .unwrap()
        .drivetrain;
        let engine = &power.engine;
        let mut state = PowerState::new(engine);
        state.rpm = engine.limiter_rpm;
        let input = VehicleInput {
            throttle: 1.0,
            ..Default::default()
        };
        state.tick(&power, input, 0.0);
        assert_eq!(state.shift_steps, 0);
        let shaft =
            power.automatic_upshift_rpm() * 1.01 / (power.gearbox.ratio(1) * RPM_PER_RADIAN);
        assert_eq!(state.tick(&power, input, shaft), 0.0);
        let before = state.rpm;
        while state.shift_steps > 1 {
            assert_eq!(state.tick(&power, input, shaft), 0.0);
        }
        assert!(state.rpm < before);
        state.tick(&power, input, shaft);
        assert_eq!(state.gear, 2);
        let shaft =
            power.automatic_upshift_rpm() * 1.01 / (power.gearbox.ratio(2) * RPM_PER_RADIAN);
        for _ in 1..MIN_GEAR_STEPS {
            state.tick(&power, input, shaft);
            assert_eq!(state.shift_steps, 0);
        }
        state.tick(&power, input, shaft);
        assert!(state.shift_steps > 0);
    }

    #[test]
    fn idle_clutch_can_only_spend_available_engine_torque() {
        let power = VehicleDefinition::from_json(
            "light-buggy.json",
            include_str!("../../../../examples/vehicles/light-buggy.json"),
        )
        .unwrap()
        .drivetrain;
        let mut power = power;
        power.gearbox.automatic = false;
        let mut state = PowerState::new(&power.engine);
        assert_eq!(state.tick(&power, VehicleInput::default(), 0.0), 0.0);
        let input = VehicleInput {
            throttle: 1.0,
            ..Default::default()
        };
        let wheel_torque = state.tick(&power, input, 0.0);
        let expected = power.engine.torque_at(power.engine.idle_rpm)
            * power.gearbox.ratio(1)
            * power.gearbox.efficiency;
        assert!((wheel_torque - expected).abs() < 0.001);
    }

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
