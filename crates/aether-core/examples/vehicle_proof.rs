use std::time::Instant;

use aether_core::{
    vehicles::{
        ChassisState, Drive, ParryVehicleWorld, Surface, Vehicle, VehicleDefinition, VehicleEvent,
        VehicleInput, VehicleWorld, VEHICLE_HZ,
    },
    ParryPhysicsWorld,
};
use glam::Vec3;
use parry3d::{math::Pose, shape::SharedShape, utils::Array2};
use serde_json::{json, Value};

const DT: f32 = 1.0 / VEHICLE_HZ as f32;
const G: f32 = 9.81;
const SPEED_100: f32 = 100.0 / 3.6;
const BUGGY: &str = include_str!("../../../examples/vehicles/light-buggy.json");
const TRUCK: &str = include_str!("../../../examples/vehicles/six-wheel-truck.json");
const RUNNER: &str = include_str!("../../../examples/vehicles/two-wheel-runner.json");

fn flat(physics: &ParryPhysicsWorld, material: u32) -> ParryVehicleWorld<'_> {
    let mut world = ParryVehicleWorld::new(physics);
    world.add_static(
        SharedShape::halfspace(Vec3::Y.to_array().into()),
        Pose::IDENTITY,
        material,
    );
    world
}

fn spawn(def: &VehicleDefinition, position: Vec3, speed: f32) -> Vehicle {
    let total_rate: f32 = def.wheels.iter().map(|w| w.suspension.spring_rate).sum();
    let height = def.wheels[0].radius + def.wheels[0].suspension.rest_length
        - def.chassis.mass * G / total_rate;
    Vehicle::new(
        def.clone(),
        ChassisState {
            position: position + Vec3::Y * height,
            linear_velocity: Vec3::Z * speed,
            ..Default::default()
        },
    )
    .unwrap()
}

fn flat_speed(car: &Vehicle) -> f32 {
    car.chassis().linear_velocity.with_y(0.0).length()
}

fn settle(car: &mut Vehicle, world: &impl VehicleWorld) {
    for _ in 0..VEHICLE_HZ {
        car.step(
            world,
            VehicleInput {
                brake: 1.0,
                ..Default::default()
            },
        );
    }
}

fn reference(def: &VehicleDefinition) -> Value {
    let power = &def.drivetrain;
    let radius = def.wheels[0].radius;
    let rad_per_rpm = std::f32::consts::TAU / 60.0;
    let ratios: Vec<_> = power
        .gearbox
        .forward_ratios
        .iter()
        .map(|r| r * power.gearbox.final_drive)
        .collect();
    let road_load = |speed: f32| {
        def.chassis.mass * G * def.tyres.rolling_resistance
            + 0.6125 * def.chassis.drag_area * speed * speed
    };
    let available = |speed: f32, ratio: f32| {
        let rpm = speed * ratio / (radius * rad_per_rpm);
        power.engine.torque_at(rpm.max(power.engine.idle_rpm)) * ratio * power.gearbox.efficiency
            / radius
    };
    let wheel_mass: f32 = def
        .wheels
        .iter()
        .map(|w| w.inertia / w.radius.powi(2))
        .sum();
    let min = def
        .wheels
        .iter()
        .map(|w| w.mount[2])
        .fold(f32::INFINITY, f32::min);
    let max = def
        .wheels
        .iter()
        .map(|w| w.mount[2])
        .fold(f32::NEG_INFINITY, f32::max);
    let (front, rear): (Vec<_>, Vec<_>) = def
        .wheels
        .iter()
        .partition(|w| w.mount[2] > (min + max) * 0.5);
    let mean_z = |wheels: &[&aether_core::vehicles::WheelDefinition]| {
        wheels.iter().map(|w| w.mount[2]).sum::<f32>() / wheels.len() as f32
    };
    let front_z = mean_z(&front);
    let rear_z = mean_z(&rear);
    let front_fraction = -rear_z / (front_z - rear_z);
    let total_rate: f32 = def.wheels.iter().map(|w| w.suspension.spring_rate).sum();
    let contact_height = (radius + def.wheels[0].suspension.rest_length
        - def.chassis.mass * G / total_rate)
        .max(0.0);
    let static_grip = |weight_fraction: f32, count: usize| {
        let load = def.chassis.mass * G * weight_fraction / count as f32;
        def.tyres.reference_load
            * (load / def.tyres.reference_load).powf(def.tyres.load_exponent)
            * def.tyres.longitudinal.peak
            * count as f32
    };
    let driven_grip = |force: f32| {
        let front_load = (front_fraction
            - force * contact_height / (def.chassis.mass * G * (front_z - rear_z)))
            .clamp(0.0, 1.0);
        match power.drive {
            Drive::Front => static_grip(front_load, front.len()),
            Drive::Rear => static_grip(1.0 - front_load, rear.len()),
            Drive::All => {
                static_grip(front_load, front.len()) + static_grip(1.0 - front_load, rear.len())
            }
        }
    };
    let mut budget = driven_grip(0.0);
    for _ in 0..8 {
        budget = driven_grip(budget);
    }
    let mut speed = 0.0;
    let mut seconds = 0.0;
    let mut gear = 0;
    while speed < SPEED_100 && seconds < 180.0 {
        if gear + 1 < ratios.len()
            && speed * ratios[gear] / (radius * rad_per_rpm) >= power.automatic_upshift_rpm()
        {
            gear += 1;
            seconds += power.gearbox.shift_time;
        }
        let force = available(speed, ratios[gear]) - road_load(speed);
        if force <= 0.0 || speed * ratios[gear] / (radius * rad_per_rpm) >= power.engine.limiter_rpm
        {
            break;
        }
        // Below idle the launch clutch slips, so the engine is not spinning up with the wheels.
        let ratio = ratios[gear];
        let reflected = if speed * ratio / (radius * rad_per_rpm) >= power.engine.idle_rpm {
            power.engine.inertia * (ratio / radius).powi(2)
        } else {
            0.0
        };
        let engine_limited = force / (def.chassis.mass + wheel_mass + reflected);
        let grip_limited = (budget - road_load(speed)) / def.chassis.mass;
        let acceleration = engine_limited.min(grip_limited);
        if acceleration <= 0.0 {
            break;
        }
        seconds += 0.025 / acceleration;
        speed += 0.025;
    }
    let mut top: f32 = 0.0;
    let mut gear_ceilings = Vec::new();
    for ratio in ratios {
        let ceiling = power.engine.limiter_rpm * rad_per_rpm * radius / ratio;
        gear_ceilings.push(ceiling * 3.6);
        let mut v = 0.0;
        while v <= ceiling {
            if available(v, ratio) >= road_load(v) {
                top = top.max(v);
            }
            v += 0.025;
        }
    }
    let top_power_kw = power
        .engine
        .torque_curve
        .iter()
        .map(|&[rpm, torque]| rpm * torque * rad_per_rpm / 1000.0)
        .fold(0.0_f32, f32::max);
    json!({
        "0_to_100_seconds": (speed >= SPEED_100).then_some(seconds),
        "top_kmh": top * 3.6,
        "limiter_kmh_by_gear": gear_ceilings,
        "peak_knot_power_kw": top_power_kw,
        "model": "Longitudinal force balance with rotating wheel mass, reflected engine inertia above idle, driven-axle grip with quasi-static load transfer, road load and shift delay. Separates torque-limited acceleration from the tyre force limit. Assumes full steady engine torque and peak available grip. Omits transient pitch, clutch synchronization, traction-control intervention and tyre slip dynamics.",
    })
}

fn straight(world: &impl VehicleWorld, def: &VehicleDefinition) -> Value {
    let mut car = spawn(def, Vec3::ZERO, 0.0);
    settle(&mut car, world);
    let mut hundred = None;
    let mut peak: f32 = 0.0;
    let mut near_end: f32 = 0.0;
    let mut shifts = Vec::new();
    let mut gear_at_50_kmh = None;
    for i in 0..(120 * VEHICLE_HZ) {
        let previous = car.gear();
        car.step(
            world,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
        let speed = flat_speed(&car);
        if car.gear() != previous {
            shifts.push(json!({
                "seconds": (i + 1) as f32 * DT,
                "kmh": speed * 3.6,
                "from": previous,
                "to": car.gear(),
            }));
        }
        if speed >= 50.0 / 3.6 && gear_at_50_kmh.is_none() {
            gear_at_50_kmh = Some(car.gear());
        }
        if speed >= SPEED_100 && hundred.is_none() {
            hundred = Some((i + 1) as f32 * DT);
        }
        if i == 115 * VEHICLE_HZ {
            near_end = speed;
        }
        peak = peak.max(speed);
    }
    let longitudinal = car.chassis().position.z;
    assert!(
        longitudinal > 300.0 && peak > 10.0,
        "vehicle failed to accelerate: travel={longitudinal}, peak={peak}"
    );
    json!({
        "0_to_100_seconds": hundred,
        "peak_kmh": peak * 3.6,
        "final_kmh": flat_speed(&car) * 3.6,
        "delta_last_5_seconds_kmh": (flat_speed(&car) - near_end) * 3.6,
        "final_gear": car.gear(),
        "gear_at_50_kmh": gear_at_50_kmh,
        "engaged_shifts": shifts,
        "final_rpm": car.engine_rpm(),
        "grounded_wheels_at_end": car.wheels().iter().filter(|w| w.grounded).count(),
    })
}

fn brake(
    road: &impl VehicleWorld,
    braking_world: &impl VehicleWorld,
    def: &VehicleDefinition,
) -> f32 {
    let mut car = spawn(def, Vec3::ZERO, 0.0);
    settle(&mut car, road);
    for _ in 0..20 * VEHICLE_HZ {
        car.step(
            road,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
        if flat_speed(&car) >= SPEED_100 {
            break;
        }
    }
    assert!(flat_speed(&car) >= SPEED_100);
    let start = car.chassis().position.z;
    for _ in 0..45 * VEHICLE_HZ {
        car.step(
            braking_world,
            VehicleInput {
                brake: 1.0,
                clutch: 1.0,
                ..Default::default()
            },
        );
        if flat_speed(&car) < 0.1 {
            return car.chassis().position.z - start;
        }
    }
    panic!("vehicle did not brake to 0.1 m/s");
}

fn step_steer(world: &impl VehicleWorld, def: &VehicleDefinition) -> Vec<f32> {
    let mut car = spawn(def, Vec3::ZERO, 0.0);
    settle(&mut car, world);
    for _ in 0..20 * VEHICLE_HZ {
        if flat_speed(&car) >= 14.0 {
            break;
        }
        car.step(
            world,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
    }
    assert!(
        flat_speed(&car) >= 14.0,
        "step-steer entry speed was not reached"
    );
    let inertia = Vec3::from_array(def.chassis.principal_inertia);
    let mut sample = vec![car.chassis().angular_velocity(inertia).y];
    for i in 1..=VEHICLE_HZ * 2 {
        car.step(
            world,
            VehicleInput {
                throttle: 0.1,
                steer: 0.15,
                ..Default::default()
            },
        );
        if i % (VEHICLE_HZ / 5) == 0 {
            sample.push(car.chassis().angular_velocity(inertia).y);
        }
    }
    assert!(sample[0].abs() < 0.02 && sample[2] > 0.1);
    sample
}

fn skidpad(world: &impl VehicleWorld, def: &VehicleDefinition) -> Value {
    let radius = 20.0;
    let center = Vec3::X * radius;
    let mut best = None;
    for target in [9.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0] {
        let mut car = spawn(def, Vec3::ZERO, 0.0);
        settle(&mut car, world);
        let mut max_error: f32 = 0.0;
        let mut g = 0.0;
        let mut speed_sum = 0.0;
        let mut prev = car.chassis().linear_velocity;
        for i in 0..20 * VEHICLE_HZ {
            let body = car.chassis();
            let radial = (body.position - center).with_y(0.0);
            let tangent = Vec3::Y.cross(radial.normalize());
            let facing = (body.orientation * Vec3::Z).with_y(0.0).normalize();
            let heading = facing.cross(tangent).y.atan2(facing.dot(tangent));
            let error = radial.length() - radius;
            let steer = 0.22 + heading * 2.2 + error * 0.12;
            let speed_error = target - flat_speed(&car);
            car.step(
                world,
                VehicleInput {
                    throttle: (0.07 + speed_error * 0.42).clamp(0.0, 1.0),
                    brake: (-0.05 - speed_error * 0.2).clamp(0.0, 1.0),
                    steer,
                    ..Default::default()
                },
            );
            let velocity = car.chassis().linear_velocity;
            if i >= 10 * VEHICLE_HZ {
                max_error = max_error.max(error.abs());
                g += (velocity - prev).dot(-radial.normalize()) / (DT * G);
                speed_sum += flat_speed(&car);
            }
            prev = velocity;
        }
        let samples = (10 * VEHICLE_HZ) as f32;
        if max_error < 1.5 && speed_sum / samples > target - 0.75 {
            best = Some(json!({
                "target_radius_m": radius,
                "radius_error_max_m": max_error,
                "average_lateral_g": g / samples,
                "average_speed_kmh": speed_sum / samples * 3.6,
            }));
        }
    }
    best.expect("no stable 20 m skidpad runs")
}

fn kerb(physics: &ParryPhysicsWorld, def: &VehicleDefinition) -> Value {
    let mut world = flat(physics, Surface::ASPHALT);
    world.add_static(
        SharedShape::cuboid(2.0, 0.1, 3.0),
        Pose::translation(0.0, 0.1, 23.0),
        Surface::DIRT,
    );
    let mut car = spawn(def, Vec3::ZERO, 0.0);
    settle(&mut car, &world);
    let mut peak_height = car.chassis().position.y;
    let mut strike_speed = None;
    for _ in 0..12 * VEHICLE_HZ {
        let speed = flat_speed(&car);
        let demand = (30.0 / 3.6 - speed) * 0.65 + 0.08;
        let events = car.step(
            &world,
            VehicleInput {
                throttle: demand.clamp(0.0, 1.0),
                brake: (-demand).clamp(0.0, 1.0),
                ..Default::default()
            },
        );
        if strike_speed.is_none()
            && events.iter().any(|e| {
                matches!(
                    e,
                    VehicleEvent::Contact {
                        material: Surface::DIRT,
                        ..
                    }
                )
            })
        {
            strike_speed = Some(speed * 3.6);
        }
        peak_height = peak_height.max(car.chassis().position.y);
        assert!(car.chassis().linear_velocity.is_finite());
        assert!(flat_speed(&car) < 20.0 && peak_height < 2.0);
        if car.chassis().position.z > 28.0 {
            break;
        }
    }
    let strike_speed = strike_speed.expect("wheel must touch the kerb");
    assert!(
        (29.0..31.0).contains(&strike_speed),
        "strike speed {strike_speed} km/h"
    );
    assert!(car.chassis().position.z > 28.0, "car stalled at the kerb");
    json!({"strike_kmh": strike_speed, "peak_com_height_m": peak_height, "exit_kmh": flat_speed(&car) * 3.6})
}

fn performance(physics: &ParryPhysicsWorld, def: &VehicleDefinition, colliders: usize) -> Value {
    let mut world = ParryVehicleWorld::new(physics);
    let side = 128;
    let heights = (0..side * side)
        .map(|i| ((i % side) as f32 * 0.41).sin() * ((i / side) as f32 * 0.33).cos() * 0.04)
        .collect();
    world.add_static(
        SharedShape::heightfield(Array2::new(side, side, heights), [200.0, 1.0, 200.0].into()),
        Pose::IDENTITY,
        Surface::DIRT,
    );
    let kerb = SharedShape::cuboid(0.6, 0.045, 0.35);
    for i in 0..colliders - 1 {
        let x = (i % 25) as f32 * 6.0 - 72.0;
        let z = (i / 25) as f32 * 7.0 - 65.0;
        world.add_static(
            kerb.clone(),
            Pose::translation(x, 0.03, z),
            Surface::WET_DIRT,
        );
    }
    let mut cars: Vec<_> = (0..50)
        .map(|i| {
            spawn(
                def,
                Vec3::new(
                    (i % 10) as f32 * 5.0 - 25.0,
                    0.0,
                    (i / 10) as f32 * 6.0 - 40.0,
                ),
                0.0,
            )
        })
        .collect();
    for car in &mut cars {
        settle(car, &world);
    }
    let mut samples = Vec::new();
    for _ in 0..120 {
        let start = Instant::now();
        for car in &mut cars {
            car.step(
                &world,
                VehicleInput {
                    throttle: 0.35,
                    ..Default::default()
                },
            );
        }
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    assert!(cars
        .iter()
        .all(|car| car.wheels().iter().filter(|w| w.grounded).count() >= 2));
    samples.sort_by(f64::total_cmp);
    json!({
        "vehicles": cars.len(),
        "static_colliders": colliders,
        "sample_ticks": samples.len(),
        "tick_hz": VEHICLE_HZ,
        "mean_ms": samples.iter().sum::<f64>() / samples.len() as f64,
        "median_ms": samples[samples.len() / 2],
        "p95_ms": samples[(samples.len() * 95).div_ceil(100) - 1],
        "profile": if cfg!(debug_assertions) {"dev"} else {"release"},
        "timer_scope": "elapsed wall time for the serial CPU update of all vehicles per tick",
    })
}

fn hash_hex(car: &Vehicle) -> String {
    use std::fmt::Write as _;
    car.snapshot()
        .state_hash()
        .iter()
        .fold(String::new(), |mut s, byte| {
            write!(s, "{byte:02x}").unwrap();
            s
        })
}

fn determinism(world: &impl VehicleWorld, def: &VehicleDefinition) -> Value {
    let mut one = spawn(def, Vec3::ZERO, 0.0);
    let mut two = spawn(def, Vec3::ZERO, 0.0);
    let mut replay = spawn(def, Vec3::ZERO, 0.0);
    let inputs: Vec<_> = (0..600)
        .map(|i| VehicleInput {
            throttle: if i < 430 { 0.8 } else { 0.0 },
            steer: ((i / 30 % 3) as f32 - 1.0) * 0.22,
            brake: if i > 500 { 0.7 } else { 0.0 },
            ..Default::default()
        })
        .collect();
    for &input in &inputs[..300] {
        one.step(world, input);
    }
    let midpoint = hash_hex(&one);
    let snapshot = serde_json::to_value(one.snapshot()).unwrap();
    replay
        .restore(serde_json::from_value(snapshot.clone()).unwrap())
        .unwrap();
    assert_eq!(one.snapshot().state_hash(), replay.snapshot().state_hash());
    for &input in &inputs[300..] {
        one.step(world, input);
        replay.step(world, input);
        assert_eq!(one.snapshot().state_hash(), replay.snapshot().state_hash());
    }
    for input in inputs {
        two.step(world, input);
    }
    assert_eq!(one.snapshot().state_hash(), two.snapshot().state_hash());
    json!({"run_one": hash_hex(&one), "run_two": hash_hex(&two), "restored_replay": hash_hex(&replay),
        "midpoint_hash": midpoint, "midpoint_snapshot": snapshot})
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("schema") {
        println!(
            "{}",
            serde_json::to_string_pretty(&VehicleDefinition::schema()).unwrap()
        );
        return;
    }
    let buggy = VehicleDefinition::from_json("light-buggy.json", BUGGY).unwrap();
    let truck = VehicleDefinition::from_json("six-wheel-truck.json", TRUCK).unwrap();
    let runner = VehicleDefinition::from_json("two-wheel-runner.json", RUNNER).unwrap();
    let physics = ParryPhysicsWorld::default();
    let road = flat(&physics, Surface::ASPHALT);
    let ice = flat(&physics, Surface::ICE);
    let acceleration: Vec<_> = [("light-buggy", &buggy), ("six-wheel-truck", &truck), ("two-wheel-runner", &runner)]
        .into_iter().map(|(name, def)| json!({"vehicle": name, "simulation": straight(&road, def), "formula": reference(def)}))
        .collect();
    let asphalt_m = brake(&road, &road, &buggy);
    let ice_m = brake(&road, &ice, &buggy);
    assert!(ice_m > 2.0 * asphalt_m && asphalt_m > 10.0);
    let fixed_rear_truck = {
        let mut def = truck.clone();
        def.axles.last_mut().unwrap().steer = 0.0;
        def
    };
    let counter_steer = step_steer(&road, &truck);
    let fixed_rear = step_steer(&road, &fixed_rear_truck);
    assert!(counter_steer[3] > fixed_rear[3] + 0.02);
    let report = json!({
        "acceleration_and_top_speed": acceleration,
        "braking_from_100_kmh": {"asphalt_m": asphalt_m, "ice_m": ice_m},
        "step_steer": {"sample_interval_s": 0.2, "yaw_rate_rad_s": step_steer(&road, &buggy)},
        "truck_multi_axle_steer": {"sample_interval_s": 0.2, "counter_steer_yaw_rate_rad_s": counter_steer,
            "fixed_rear_yaw_rate_rad_s": fixed_rear},
        "skidpad": skidpad(&road, &buggy),
        "kerb_20_cm": kerb(&physics, &buggy),
        "heightfield": performance(&physics, &buggy, 1),
        "heightfield_with_static_colliders": performance(&physics, &buggy, 500),
        "determinism": determinism(&road, &buggy),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
