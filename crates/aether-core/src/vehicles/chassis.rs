use glam::{Quat, Vec3};
use std::time::Duration;

pub const VEHICLE_HZ: u32 = 60;
pub(super) const SUBSTEPS: u32 = 4;
pub(super) const DT: f32 = 1.0 / (VEHICLE_HZ * SUBSTEPS) as f32;

/// Fixed tick accumulator. Pass elapsed wall-clock time and supply input by
/// simulation tick if replay or independence from caller cadence is required.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleClock {
    phase: u32,
}

impl VehicleClock {
    pub fn advance(&mut self, elapsed: Duration) -> u64 {
        let scaled = u128::from(self.phase) + elapsed.as_nanos() * u128::from(VEHICLE_HZ);
        self.phase = (scaled % 1_000_000_000) as u32;
        (scaled / 1_000_000_000).min(u128::from(u64::MAX)) as u64
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChassisState {
    pub position: Vec3,
    pub orientation: Quat,
    pub linear_velocity: Vec3,
    /// World-space angular momentum. Inertia is supplied in chassis principal axes.
    pub angular_momentum: Vec3,
}

impl Default for ChassisState {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            orientation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_momentum: Vec3::ZERO,
        }
    }
}

impl ChassisState {
    pub fn angular_velocity(&self, inertia: Vec3) -> Vec3 {
        self.orientation * ((self.orientation.conjugate() * self.angular_momentum) / inertia)
    }

    pub(super) fn integrate(&mut self, mass: f32, inertia: Vec3, force: Vec3, torque: Vec3) {
        self.linear_velocity += force * (DT / mass);
        self.position += self.linear_velocity * DT;
        self.angular_momentum += torque * DT;
        self.orientation = (Quat::from_scaled_axis(self.angular_velocity(inertia) * DT)
            * self.orientation)
            .normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_and_off_axis_torque_change_momentum() {
        let mut body = ChassisState {
            orientation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            ..Default::default()
        };
        let inertia = Vec3::new(2.0, 3.0, 4.0);
        for _ in 0..VEHICLE_HZ * SUBSTEPS {
            body.integrate(2.0, inertia, Vec3::X * 6.0, Vec3::X * 4.0);
        }
        assert!((body.linear_velocity.x - 3.0).abs() < 1e-4);
        assert!((body.position.x - 1.5).abs() < 0.01);
        assert!((body.angular_momentum.x - 4.0).abs() < 1e-4);
        assert!((body.angular_velocity(inertia).x - 1.0).abs() < 1e-4);
        assert!((body.orientation.length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn caller_cadence_does_not_change_tick_budget() {
        fn run(cadence: u64) -> (u64, VehicleClock) {
            let mut clock = VehicleClock::default();
            let ticks = (0..cadence)
                .map(|i| {
                    clock.advance(Duration::from_nanos(
                        (i + 1) * 1_000_000_000 / cadence - i * 1_000_000_000 / cadence,
                    ))
                })
                .sum();
            (ticks, clock)
        }
        assert_eq!(run(30), (u64::from(VEHICLE_HZ), VehicleClock::default()));
        assert_eq!(run(120), run(30));
    }
}
