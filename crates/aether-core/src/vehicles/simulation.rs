use glam::{Quat, Vec3};
use parry3d::shape::Cuboid;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    chassis::{DT, SUBSTEPS},
    definition::{sane_position, MAX_WHEELS},
    drivetrain::{wheel_torque, PowerState, MIN_GEAR_STEPS},
    suspension::{anti_roll, contact, steering_angle, WheelContact},
    tyre::slips,
    Cast, ChassisState, Differential, Drive, Surface, VehicleDefinition, VehicleInput,
    VehicleWorld, WheelState,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VehicleEvent {
    /// A new suspension contact. Load is in newtons.
    Contact {
        wheel: usize,
        point: Vec3,
        material: u32,
        load: f32,
    },
    /// Chassis collision impulse, in newton-seconds.
    Impulse {
        point: Vec3,
        material: u32,
        magnitude: f32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleSnapshot {
    position: [f32; 3],
    orientation: [f32; 4],
    linear_velocity: [f32; 3],
    angular_momentum: [f32; 3],
    #[serde(deserialize_with = "super::definition::read_snapshot_wheels")]
    wheels: Vec<WheelState>,
    power: PowerState,
    water_depth: f32,
    ticks: u64,
}

impl VehicleSnapshot {
    /// SHA-256 over the exact little-endian state bits in field order.
    /// Replay requires the same definition, world and input sequence.
    pub fn state_hash(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        for value in self
            .position
            .into_iter()
            .chain(self.orientation)
            .chain(self.linear_velocity)
            .chain(self.angular_momentum)
            .chain([self.power.rpm, self.water_depth])
        {
            digest.update(value.to_bits().to_le_bytes());
        }
        digest.update(self.ticks.to_le_bytes());
        digest.update([self.power.gear as u8, self.power.target as u8]);
        digest.update(self.power.shift_steps.to_le_bytes());
        digest.update(self.power.dwell_steps.to_le_bytes());
        for wheel in &self.wheels {
            for value in [
                wheel.angular_speed,
                wheel.rotation,
                wheel.compression,
                wheel.load,
            ] {
                digest.update(value.to_bits().to_le_bytes());
            }
            digest.update([u8::from(wheel.grounded)]);
            digest.update([u8::from(wheel.material.is_some())]);
            digest.update(wheel.material.unwrap_or_default().to_le_bytes());
            digest.update(wheel.collider.unwrap_or_default().to_le_bytes());
        }
        digest.finalize().into()
    }
}

pub struct Vehicle {
    definition: VehicleDefinition,
    body: ChassisState,
    wheels: Vec<WheelState>,
    power: PowerState,
    water_depth: f32,
    ticks: u64,
    contacts: Vec<Option<WheelContact>>,
    driven: Vec<usize>,
    drive_torques: Vec<f32>,
    events: Vec<VehicleEvent>,
    wheelbase: f32,
    inertia: Vec3,
    collider: Cuboid,
}

impl Vehicle {
    pub fn new(definition: VehicleDefinition, body: ChassisState) -> Result<Self, String> {
        definition.validate("vehicle definition")?;
        validate_body(&body)?;
        let (front, rear) = definition.wheelbase_bounds();
        let midpoint = (front + rear) * 0.5;
        let driven = definition
            .wheels
            .iter()
            .enumerate()
            .filter_map(|(i, wheel)| {
                let driven = match definition.drivetrain.drive {
                    Drive::Front => wheel.mount[2] > midpoint,
                    Drive::Rear => wheel.mount[2] <= midpoint,
                    Drive::All => true,
                };
                driven.then_some(i)
            })
            .collect();
        let count = definition.wheels.len();
        Ok(Self {
            body,
            wheels: vec![WheelState::default(); count],
            power: PowerState::new(&definition.drivetrain.engine),
            water_depth: 0.0,
            ticks: 0,
            contacts: vec![None; count],
            driven,
            drive_torques: vec![0.0; count],
            events: Vec::with_capacity(count + 4),
            wheelbase: front - rear,
            inertia: Vec3::from_array(definition.chassis.principal_inertia),
            collider: Cuboid::new(
                Vec3::from_array(definition.chassis.half_extents)
                    .to_array()
                    .into(),
            ),
            definition,
        })
    }

    pub fn chassis(&self) -> &ChassisState {
        &self.body
    }
    pub fn wheels(&self) -> &[WheelState] {
        &self.wheels
    }
    pub fn definition(&self) -> &VehicleDefinition {
        &self.definition
    }
    pub fn gear(&self) -> i8 {
        self.power.gear
    }
    pub fn engine_rpm(&self) -> f32 {
        self.power.rpm
    }
    pub fn water_depth(&self) -> f32 {
        self.water_depth
    }
    pub fn exceeds_wading_depth(&self) -> bool {
        self.water_depth > self.definition.wading_depth
    }

    pub fn snapshot(&self) -> VehicleSnapshot {
        VehicleSnapshot {
            position: self.body.position.to_array(),
            orientation: self.body.orientation.to_array(),
            linear_velocity: self.body.linear_velocity.to_array(),
            angular_momentum: self.body.angular_momentum.to_array(),
            wheels: self.wheels.clone(),
            power: self.power,
            water_depth: self.water_depth,
            ticks: self.ticks,
        }
    }

    pub fn restore(&mut self, snapshot: VehicleSnapshot) -> Result<(), String> {
        let body = ChassisState {
            position: Vec3::from_array(snapshot.position),
            orientation: Quat::from_array(snapshot.orientation),
            linear_velocity: Vec3::from_array(snapshot.linear_velocity),
            angular_momentum: Vec3::from_array(snapshot.angular_momentum),
        };
        validate_body(&body)?;
        let last_gear = self.definition.drivetrain.gearbox.forward_ratios.len() as i8;
        let engine = &self.definition.drivetrain.engine;
        if snapshot.wheels.len() != self.wheels.len()
            || snapshot.wheels.iter().any(|w| {
                !(-1e6..=1e6).contains(&w.angular_speed)
                    || !(0.0..=std::f32::consts::TAU).contains(&w.rotation)
                    || !(-5.0..=10.0).contains(&w.compression)
                    || !(0.0..=1e10).contains(&w.load)
                    || w.grounded != w.material.is_some()
                    || w.grounded != w.collider.is_some()
            })
            || !(-1..=last_gear).contains(&snapshot.power.gear)
            || !(-1..=last_gear).contains(&snapshot.power.target)
            || !(engine.idle_rpm..=engine.limiter_rpm).contains(&snapshot.power.rpm)
            || !(0..=(self.definition.drivetrain.gearbox.shift_time / DT).ceil() as u32)
                .contains(&snapshot.power.shift_steps)
            || snapshot.power.dwell_steps > MIN_GEAR_STEPS
            || !snapshot.water_depth.is_finite()
            || snapshot.water_depth < 0.0
        {
            return Err("vehicle snapshot has invalid wheel, drivetrain or water state".into());
        }
        self.body = body;
        self.wheels = snapshot.wheels;
        self.power = snapshot.power;
        self.water_depth = snapshot.water_depth;
        self.ticks = snapshot.ticks;
        self.events.clear();
        Ok(())
    }

    /// Advances one tick. Events remain valid until the next tick or restore.
    pub fn step(&mut self, world: &impl VehicleWorld, input: VehicleInput) -> &[VehicleEvent] {
        let input = input.sanitized();
        self.events.clear();
        for _ in 0..SUBSTEPS {
            self.substep(world, input);
        }
        self.ticks = self.ticks.wrapping_add(1);
        &self.events
    }

    fn substep(&mut self, world: &impl VehicleWorld, input: VehicleInput) {
        let definition = &self.definition;
        let angular_velocity = self.body.angular_velocity(self.inertia);
        let mut wrench = Wrench::default();
        let velocity = self.body.linear_velocity;
        wrench.force = world.gravity() * definition.chassis.mass
            - velocity * (0.6125 * definition.chassis.drag_area * velocity.length());
        self.water_depth = 0.0;
        if let Some(water) = world.buoyancy(&self.body, definition.wading_depth) {
            if water.depth.is_finite() && water.force.is_finite() && water.point.is_finite() {
                self.water_depth = water.depth.max(0.0);
                wrench.at(water.force, water.point - self.body.position);
            }
        }
        for (i, wheel) in definition.wheels.iter().enumerate() {
            let steer =
                input.steer * definition.max_steer_radians * definition.axles[wheel.axle].steer;
            let previous = (self.wheels[i].collider, self.wheels[i].material);
            self.contacts[i] = contact(
                world,
                &self.body,
                angular_velocity,
                wheel,
                &mut self.wheels[i],
                steering_angle(steer, self.wheelbase, wheel.mount[0]),
            );
            if let Some(contact) = self.contacts[i]
                .filter(|c| (Some(c.hit.collider), Some(c.hit.material)) != previous)
            {
                self.events.push(VehicleEvent::Contact {
                    wheel: i,
                    point: contact.hit.point,
                    material: contact.hit.material,
                    load: self.wheels[i].load,
                });
            }
        }
        anti_roll(&definition.wheels, &definition.axles, &mut self.wheels);
        self.drive(input);
        self.apply_wheels(input, &mut wrench);
        if matches!(
            self.definition.drivetrain.differential,
            Differential::Locked
        ) {
            let speed = self.driven_speed();
            for &i in &self.driven {
                let wheel = &mut self.wheels[i];
                wheel.rotation = (wheel.rotation + (speed - wheel.angular_speed) * DT)
                    .rem_euclid(std::f32::consts::TAU);
                wheel.angular_speed = speed;
            }
        }

        let start = self.body.position;
        self.body.integrate(
            self.definition.chassis.mass,
            self.inertia,
            wrench.force,
            wrench.torque,
        );
        self.resolve_chassis(world, start);
        self.resolve_overlaps(world);
    }

    fn driven_speed(&self) -> f32 {
        let (momentum, inertia) = self.driven.iter().fold((0.0, 0.0), |(m, j), &i| {
            let wheel_inertia = self.definition.wheels[i].inertia;
            (
                m + self.wheels[i].angular_speed * wheel_inertia,
                j + wheel_inertia,
            )
        });
        momentum / inertia
    }

    fn drive(&mut self, mut input: VehicleInput) {
        let mean = self.driven_speed();
        let power = &self.definition.drivetrain;
        if power.traction_control {
            let direction = f32::from(self.power.gear.signum());
            let throttle_scale = self
                .driven
                .iter()
                .filter_map(|&i| {
                    let contact = self.contacts[i]?;
                    let speed = contact.velocity.dot(contact.forward);
                    let tread = self.wheels[i].angular_speed * self.definition.wheels[i].radius;
                    let (ratio, _) = slips(tread, speed, 0.0);
                    Some((1.7 - ratio * direction * 4.0).clamp(0.0, 1.0))
                })
                .fold(1.0, f32::min);
            input.throttle *= throttle_scale;
        }
        let torque = self.power.tick(power, input, mean);
        let share = torque / self.driven.len() as f32;
        let mut total = 0.0;
        for &i in &self.driven {
            self.drive_torques[i] = wheel_torque(
                power.differential,
                self.wheels[i],
                self.definition.wheels[i].inertia,
                mean,
                share,
            );
            total += self.drive_torques[i];
        }
        let correction = (total - torque) / self.driven.len() as f32;
        for &i in &self.driven {
            self.drive_torques[i] -= correction;
        }
    }

    fn apply_wheels(&mut self, input: VehicleInput, wrench: &mut Wrench) {
        let definition = &self.definition;
        let power = &definition.drivetrain;
        let mass = definition.chassis.mass / self.wheels.len() as f32;
        let parking = input.handbrake > 0.0
            && input.throttle == 0.0
            && self.body.linear_velocity.length_squared() < 0.25_f32.powi(2)
            && self.body.angular_velocity(self.inertia).length_squared() < 0.5_f32.powi(2);
        let mut parking_grip = parking.then(|| [ParkingContact::default(); MAX_WHEELS]);
        for (i, wheel) in definition.wheels.iter().enumerate() {
            let state = &mut self.wheels[i];
            let handbrake = if definition.axles[wheel.axle].handbrake {
                power.handbrake_torque * input.handbrake
            } else {
                0.0
            };
            let mut brake = power.brake_torque * input.brake;
            let drive = self.drive_torques[i];
            let Some(contact) = self.contacts[i] else {
                state.spin(wheel.inertia, drive, brake + handbrake);
                continue;
            };
            let surface = Surface::lookup(&definition.surface_overrides, contact.hit.material);
            let speed = contact.velocity.dot(contact.forward);
            let sideways = contact.velocity.dot(contact.right);
            let tread = state.angular_speed * wheel.radius;
            let (ratio, _) = slips(tread, speed, sideways);
            if power.abs && speed.abs() > 2.0 {
                brake *= (1.7 + ratio * speed.signum() * 6.0).clamp(0.0, 1.0);
            }
            let rolling = definition.tyres.rolling_resistance
                * surface.rolling_multiplier
                * state.load
                * wheel.radius;
            let previous_rotation = state.rotation;
            let previous_spin = state.angular_speed;
            state.spin(wheel.inertia, drive, brake + handbrake + rolling);
            let slip_speed = state.angular_speed * wheel.radius - speed;
            let (ratio, angle) = slips(state.angular_speed * wheel.radius, speed, sideways);
            let (mut longitudinal, mut lateral) =
                definition.tyres.force(state.load, surface, (ratio, angle));
            // Do not let a single patch impulse reverse the relative velocity.
            let max_x =
                slip_speed.abs() / (DT * (1.0 / mass + wheel.radius.powi(2) / wheel.inertia));
            let max_y = sideways.abs() * mass / DT;
            longitudinal = longitudinal.clamp(-max_x, max_x);
            lateral = lateral.clamp(-max_y, max_y);
            if let Some(grip) = &mut parking_grip {
                let spin_torque = (previous_spin * wheel.inertia / DT + drive).abs();
                let brake_force = if handbrake > 0.0 && state.angular_speed == 0.0 {
                    (brake + handbrake - spin_torque).max(0.0) / wheel.radius
                } else {
                    0.0
                };
                lateral = 0.0;
                if brake_force > 0.0 {
                    longitudinal = 0.0;
                }
                grip[i] = ParkingContact {
                    grip: definition.tyres.grip(state.load, surface),
                    brake_force,
                    rolling_force: longitudinal,
                };
            }
            state.rotation = previous_rotation;
            state.spin(wheel.inertia, -longitudinal * wheel.radius, 0.0);
            wrench.at(
                contact.hit.normal * state.load
                    + contact.forward * longitudinal
                    + contact.right * lateral,
                contact.arm,
            );
        }
        if let Some(grip) = &parking_grip {
            self.apply_parking_grip(grip, wrench);
        }
    }

    fn apply_parking_grip(&self, grip: &[ParkingContact], wrench: &mut Wrench) {
        // Solve against next-step patch velocity so a stationary tyre can oppose gravity.
        let inv_mass = self.definition.chassis.mass.recip();
        let orientation = self.body.orientation;
        let angular_response =
            |moment: Vec3| orientation * ((orientation.conjugate() * moment) / self.inertia);
        let tyres = &self.definition.tyres;
        let mut applied = [(0.0_f32, 0.0_f32); MAX_WHEELS];
        for _ in 0..6 {
            for (i, &contact) in self.contacts.iter().enumerate() {
                let Some(contact) = contact else { continue };
                let ParkingContact {
                    grip,
                    brake_force,
                    rolling_force,
                } = grip[i];
                if grip == 0.0 {
                    continue;
                }
                let next_velocity = contact.velocity
                    + wrench.force * (DT * inv_mass)
                    + angular_response(wrench.torque * DT).cross(contact.arm);
                let cancel = |axis: Vec3| {
                    let moment = contact.arm.cross(axis);
                    -next_velocity.dot(axis)
                        / (DT * (inv_mass + moment.dot(angular_response(moment))))
                };
                let (x, y) = applied[i];
                let limit_x = grip * tyres.longitudinal.peak;
                let limit_y = grip * tyres.lateral.peak;
                let mut next_x = (x + cancel(contact.forward)).clamp(-brake_force, brake_force);
                let mut next_y = y + cancel(contact.right);
                if brake_force == 0.0 {
                    let used = (rolling_force / limit_x).clamp(-1.0, 1.0);
                    let available = limit_y * (1.0 - used * used).sqrt();
                    next_y = next_y.clamp(-available, available);
                } else {
                    let scale = (next_x / limit_x).hypot(next_y / limit_y).max(1.0);
                    next_x /= scale;
                    next_y /= scale;
                }
                applied[i] = (next_x, next_y);
                wrench.at(
                    contact.forward * (next_x - x) + contact.right * (next_y - y),
                    contact.arm,
                );
            }
        }
    }

    fn resolve_chassis(&mut self, world: &impl VehicleWorld, mut start: Vec3) {
        let mut displacement = self.body.position - start;
        let offset =
            self.body.orientation * Vec3::from_array(self.definition.chassis.collision_offset);
        let mut remaining = DT;
        for _ in 0..3 {
            let Some(hit) = world.shape_cast(Cast {
                shape: &self.collider,
                origin: start + offset,
                orientation: self.body.orientation,
                displacement,
            }) else {
                self.body.position = start + displacement;
                return;
            };
            start += displacement * hit.fraction + hit.normal * 0.001;
            self.body.position = start;
            self.collision_impulse(hit.point, hit.normal, hit.material);
            remaining *= 1.0 - hit.fraction;
            let velocity = self.body.linear_velocity;
            displacement = (velocity - hit.normal * velocity.dot(hit.normal).min(0.0)) * remaining;
            if displacement.length_squared() < 1e-10 {
                return;
            }
        }
    }

    fn resolve_overlaps(&mut self, world: &impl VehicleWorld) {
        let offset =
            self.body.orientation * Vec3::from_array(self.definition.chassis.collision_offset);
        for _ in 0..3 {
            let Some(overlap) = world.overlap(
                &self.collider,
                self.body.position + offset,
                self.body.orientation,
            ) else {
                break;
            };
            self.collision_impulse(overlap.point, overlap.normal, overlap.material);
            self.body.position += overlap.normal * (overlap.depth + 0.001);
        }
    }

    fn collision_impulse(&mut self, point: Vec3, normal: Vec3, material: u32) {
        let arm = point - self.body.position;
        let point_velocity =
            self.body.linear_velocity + self.body.angular_velocity(self.inertia).cross(arm);
        let closing = -point_velocity.dot(normal);
        if closing <= 0.0 {
            return;
        }
        let inv_mass = self.definition.chassis.mass.recip();
        let orientation = self.body.orientation;
        let angular_response =
            |moment: Vec3| orientation * ((orientation.conjugate() * moment) / self.inertia);
        let normal_moment = arm.cross(normal);
        let normal_response = angular_response(normal_moment);
        let magnitude = closing / (inv_mass + normal_moment.dot(normal_response));
        let mut impulse = normal * magnitude;
        let after_normal =
            point_velocity + impulse * inv_mass + (normal_response * magnitude).cross(arm);
        let slip = after_normal - normal * after_normal.dot(normal);
        if let Some(tangent) = slip.try_normalize() {
            let moment = arm.cross(tangent);
            let stop = slip.length() / (inv_mass + moment.dot(angular_response(moment)));
            let surface = Surface::lookup(&self.definition.surface_overrides, material);
            impulse -= tangent * stop.min(0.65 * surface.grip * magnitude);
        }
        self.body.linear_velocity += impulse * inv_mass;
        self.body.angular_momentum += arm.cross(impulse);
        self.events.push(VehicleEvent::Impulse {
            point,
            material,
            magnitude,
        });
    }
}

fn validate_body(body: &ChassisState) -> Result<(), String> {
    if !sane_position(body.position)
        || !sane_position(body.linear_velocity)
        || !sane_position(body.angular_momentum)
        || !body.orientation.is_finite()
        || (body.orientation.length_squared() - 1.0).abs() > 1e-4
    {
        return Err("vehicle chassis pose, velocity or momentum is invalid".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct ParkingContact {
    grip: f32,
    brake_force: f32,
    rolling_force: f32,
}

#[derive(Default)]
struct Wrench {
    force: Vec3,
    torque: Vec3,
}

impl Wrench {
    fn at(&mut self, force: Vec3, arm: Vec3) {
        self.force += force;
        self.torque += arm.cross(force);
    }
}
