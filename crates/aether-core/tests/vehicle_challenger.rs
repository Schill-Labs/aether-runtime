use std::time::Duration;

use aether_core::{
    vehicles::{
        Buoyancy, Cast, CastHit, ChassisState, Differential, Drive, ParryVehicleWorld, Surface,
        Vehicle, VehicleClock, VehicleDefinition, VehicleEvent, VehicleInput, VehicleWorld,
        MIN_GEAR_TIME_S, VEHICLE_HZ,
    },
    ParryPhysicsWorld,
};
use glam::{Quat, Vec3};
use parry3d::{math::Pose, shape::SharedShape};

const BUGGY: &str = include_str!("../../../examples/vehicles/light-buggy.json");

fn definition() -> VehicleDefinition {
    VehicleDefinition::from_json("light-buggy.json", BUGGY).unwrap()
}

fn spawn(position: Vec3, orientation: Quat, velocity: Vec3) -> Vehicle {
    Vehicle::new(
        definition(),
        ChassisState {
            position,
            orientation,
            linear_velocity: velocity,
            ..Default::default()
        },
    )
    .unwrap()
}

fn floor(physics: &ParryPhysicsWorld) -> ParryVehicleWorld<'_> {
    let mut world = ParryVehicleWorld::new(physics);
    world.add_static(
        SharedShape::halfspace([0.0, 1.0, 0.0].into()),
        Pose::IDENTITY,
        Surface::ASPHALT,
    );
    world
}

#[test]
fn invalid_mass_identifies_file_and_field() {
    for mass in [0.0, -1.0] {
        let mut json: serde_json::Value = serde_json::from_str(BUGGY).unwrap();
        json["chassis"]["mass"] = mass.into();
        let error = VehicleDefinition::from_json("bad.json", &json.to_string()).unwrap_err();
        assert!(error.contains("bad.json: chassis.mass"), "{error}");
    }
    let mut json: serde_json::Value = serde_json::from_str(BUGGY).unwrap();
    json["chassis"]["mass"] = "heavy".into();
    let error = VehicleDefinition::from_json("bad.json", &json.to_string()).unwrap_err();
    assert!(error.contains("bad.json: chassis.mass"), "{error}");
}

#[test]
fn out_of_range_unsigned_values_name_their_fields() {
    let mut json: serde_json::Value = serde_json::from_str(BUGGY).unwrap();
    json["wheels"][0]["axle"] = (-1).into();
    let error = VehicleDefinition::from_json("bad.json", &json.to_string()).unwrap_err();
    assert!(error.contains("bad.json: wheels[0].axle"), "{error}");

    let mut json: serde_json::Value = serde_json::from_str(BUGGY).unwrap();
    json["surface_overrides"] = serde_json::json!([
        {"id": u64::from(u32::MAX) + 1, "grip": 1.0, "rolling_multiplier": 1.0}
    ]);
    let error = VehicleDefinition::from_json("bad.json", &json.to_string()).unwrap_err();
    assert!(
        error.contains("bad.json: surface_overrides[0].id"),
        "{error}"
    );
}

#[test]
fn vehicle_lists_reject_oversized_json_with_the_field_name() {
    use serde_json::{json, Value};
    for (path, field, max) in [
        ("/access", "access", 256),
        ("/surface_overrides", "surface_overrides", 256),
        (
            "/drivetrain/engine/torque_curve",
            "drivetrain.engine.torque_curve",
            256,
        ),
        (
            "/drivetrain/gearbox/forward_ratios",
            "drivetrain.gearbox.forward_ratios",
            16,
        ),
        ("/wheels", "wheels", 64),
        ("/axles", "axles", 64),
    ] {
        let mut doc: Value = serde_json::from_str(BUGGY).unwrap();
        if path == "/surface_overrides" {
            doc["surface_overrides"] = json!([{"id": 0, "grip": 1, "rolling_multiplier": 1}]);
        }
        let list = doc.pointer_mut(path).unwrap();
        let item = list
            .get(0)
            .cloned()
            .unwrap_or_else(|| json!({"id": 0, "grip": 1, "rolling_multiplier": 1}));
        *list = Value::Array(vec![item; max + 1]);
        let error = VehicleDefinition::from_json("bad.json", &doc.to_string()).unwrap_err();
        assert!(
            error.starts_with(&format!(
                "bad.json: {field} must contain at most {max} entries"
            )),
            "{error}"
        );
    }

    let mut def = definition();
    let surface = Surface {
        id: 42,
        grip: 1.0,
        rolling_multiplier: 1.0,
    };
    def.surface_overrides = vec![surface, surface];
    let error = def.validate("bad.json").unwrap_err();
    assert_eq!(error, "bad.json: surface_overrides[1].id is duplicated");
}

#[test]
fn nonfinite_controls_match_neutral_input_bit_for_bit() {
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let mut neutral = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
    let mut invalid = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
    for _ in 0..120 {
        neutral.step(&world, VehicleInput::default());
        invalid.step(
            &world,
            VehicleInput {
                throttle: f32::NAN,
                brake: f32::INFINITY,
                steer: f32::NEG_INFINITY,
                clutch: f32::NAN,
                handbrake: f32::NAN,
                gear: None,
            },
        );
    }
    assert_eq!(
        neutral.snapshot().state_hash(),
        invalid.snapshot().state_hash()
    );
}

#[test]
fn sustained_unsupported_throttle_keeps_wheel_state_bounded() {
    let vacuum = ParryPhysicsWorld::new([0.0; 3]);
    let world = ParryVehicleWorld::new(&vacuum);
    let mut car = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
    for _ in 0..180 * VEHICLE_HZ {
        car.step(
            &world,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
    }
    assert_eq!(car.chassis().position, Vec3::Y);
    assert!(car.wheels().iter().all(|wheel| !wheel.grounded
        && wheel.load == 0.0
        && wheel.rotation.is_finite()
        && wheel.angular_speed.abs() < 400.0));
    assert!(car.wheels()[2].angular_speed > 50.0);
    assert!(car.engine_rpm() <= car.definition().drivetrain.engine.limiter_rpm);
}

#[test]
fn upside_down_chassis_contacts_floor_and_stays_above_it() {
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let mut car = spawn(
        Vec3::Y * 2.0,
        Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
        Vec3::ZERO,
    );
    let mut impulse: f32 = 0.0;
    for _ in 0..8 * VEHICLE_HZ {
        for event in car.step(&world, VehicleInput::default()) {
            if let VehicleEvent::Impulse { magnitude, .. } = event {
                impulse = impulse.max(*magnitude);
            }
        }
        assert!(car.chassis().position.y > -0.15, "{:?}", car.chassis());
        assert!(car.chassis().linear_velocity.length() < 10.0);
    }
    assert!(impulse > 500.0);
    assert!(car.chassis().linear_velocity.length() < 1.0);
}

#[test]
fn chassis_sliding_on_its_roof_comes_to_rest() {
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let mut def = definition();
    def.chassis.drag_area = 0.0;
    let mut car = Vehicle::new(
        def,
        ChassisState {
            position: Vec3::Y * 0.55,
            orientation: Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
            linear_velocity: Vec3::Z * 6.0,
            ..Default::default()
        },
    )
    .unwrap();
    let mut settled_position = Vec3::ZERO;
    for tick in 0..5 * VEHICLE_HZ {
        car.step(&world, VehicleInput::default());
        if tick == 4 * VEHICLE_HZ {
            settled_position = car.chassis().position;
        }
    }
    assert!((car.chassis().position - settled_position).length() < 0.05);
    assert!(
        car.chassis().linear_velocity.with_y(0.0).length() < 0.1,
        "{:?}",
        car.chassis()
    );
    assert!((car.chassis().orientation * Vec3::Y).y < -0.9);
    assert!(car.chassis().position.z < 12.0);
}

#[test]
fn chassis_sweep_stops_a_300_kmh_impact_into_a_thin_wall() {
    let physics = ParryPhysicsWorld::default();
    let mut world = floor(&physics);
    world.add_static(
        SharedShape::cuboid(40.0, 3.0, 0.02),
        Pose::translation(0.0, 3.0, 5.0),
        Surface::WET_ASPHALT,
    );
    let mut car = spawn(Vec3::Y * 0.65, Quat::IDENTITY, Vec3::Z * (300.0 / 3.6));
    let mut impulse = 0.0;
    for _ in 0..VEHICLE_HZ {
        for event in car.step(&world, VehicleInput::default()) {
            if let VehicleEvent::Impulse {
                magnitude,
                material: Surface::WET_ASPHALT,
                ..
            } = event
            {
                impulse += magnitude;
            }
        }
        assert!(car.chassis().position.z < 5.0, "{:?}", car.chassis());
        assert!(car.chassis().linear_velocity.is_finite());
    }
    assert!(impulse > 8_000.0);
    assert!(car.chassis().linear_velocity.z < 10.0);
}

#[test]
fn manual_shift_disengages_at_limiter_and_engages_target_after_delay() {
    let mut def = definition();
    def.drivetrain.gearbox.automatic = false;
    let limiter = def.drivetrain.engine.limiter_rpm;
    let vacuum = ParryPhysicsWorld::new([0.0; 3]);
    let world = ParryVehicleWorld::new(&vacuum);
    let mut car = Vehicle::new(def, ChassisState::default()).unwrap();
    for _ in 0..VEHICLE_HZ * 3 {
        car.step(
            &world,
            VehicleInput {
                throttle: 1.0,
                clutch: 1.0,
                ..Default::default()
            },
        );
    }
    assert!(car.engine_rpm() >= limiter - 121.0);
    assert!(car.wheels().iter().all(|w| w.angular_speed == 0.0));
    let shift = VehicleInput {
        throttle: 1.0,
        gear: Some(2),
        ..Default::default()
    };
    for _ in 0..10 {
        car.step(&world, shift);
        assert_eq!(car.gear(), 1);
        assert!(car.wheels().iter().all(|w| w.angular_speed == 0.0));
    }
    for _ in 0..5 {
        car.step(&world, shift);
    }
    assert_eq!(car.gear(), 2);
    assert!(car.wheels()[2].angular_speed > 0.0 && car.engine_rpm() <= limiter);
}

#[test]
fn frame_sampled_inputs_at_30_and_120_hz_match_unrestored_replay() {
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let run = |cadence: u64, restore: bool| {
        let mut car = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
        let mut clock = VehicleClock::default();
        let mut tick = 0;
        let mut zero_tick_frames = 0;
        let mut multi_tick_frames = 0;
        for frame in 0..cadence * 5 {
            // Changes at common render boundaries give both runs the same control timeline.
            let throttle = frame < 4 * cadence;
            let input = VehicleInput {
                throttle: if throttle { 1.0 } else { 0.0 },
                brake: if throttle { 0.0 } else { 0.6 },
                steer: if frame < 2 * cadence { 0.0 } else { 0.1 },
                ..Default::default()
            };
            let elapsed = (frame + 1) * 1_000_000_000 / cadence - frame * 1_000_000_000 / cadence;
            let steps = clock.advance(Duration::from_nanos(elapsed));
            zero_tick_frames += u64::from(steps == 0);
            multi_tick_frames += u64::from(steps > 1);
            for _ in 0..steps {
                car.step(&world, input);
                tick += 1;
                if restore && tick == 151 {
                    let encoded = serde_json::to_string(&car.snapshot()).unwrap();
                    car = spawn(Vec3::ZERO, Quat::IDENTITY, Vec3::ZERO);
                    car.restore(serde_json::from_str(&encoded).unwrap())
                        .unwrap();
                }
            }
        }
        assert_eq!(tick, VEHICLE_HZ * 5);
        assert_eq!(zero_tick_frames > 0, cadence == 120);
        assert_eq!(multi_tick_frames > 0, cadence == 30);
        assert!(car.chassis().position.z > 10.0);
        car.snapshot().state_hash()
    };
    let baseline = run(30, false);
    assert_eq!(baseline, run(120, false));
    assert_eq!(baseline, run(30, true));
    assert_eq!(baseline, run(120, true));
}

#[test]
fn parked_flat_stays_still_and_buoyancy_hook_supplies_force() {
    struct Water<'a>(ParryVehicleWorld<'a>);
    impl VehicleWorld for Water<'_> {
        fn gravity(&self) -> Vec3 {
            self.0.gravity()
        }
        fn ray_cast(&self, origin: Vec3, displacement: Vec3) -> Option<CastHit> {
            self.0.ray_cast(origin, displacement)
        }
        fn shape_cast(&self, cast: Cast<'_>) -> Option<CastHit> {
            self.0.shape_cast(cast)
        }
        fn buoyancy(&self, body: &ChassisState, wading_depth: f32) -> Option<Buoyancy> {
            Some(Buoyancy {
                depth: wading_depth + 0.1,
                force: Vec3::Y * 9000.0,
                point: body.position,
            })
        }
    }
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let mut car = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
    for _ in 0..VEHICLE_HZ * 10 {
        car.step(&world, VehicleInput::default());
    }
    let height = car.chassis().position.y;
    assert!(car.chassis().linear_velocity.length() < 0.003);
    assert!(car.chassis().position.with_y(0.0).length() < 0.003);
    let water = Water(world);
    for _ in 0..VEHICLE_HZ {
        car.step(&water, VehicleInput::default());
    }
    assert!(car.exceeds_wading_depth());
    assert!(car.chassis().position.y > height + 0.5);
}

#[test]
fn handbrake_holds_on_a_fifteen_degree_slope() {
    let physics = ParryPhysicsWorld::default();
    let tilt = Quat::from_rotation_x(15_f32.to_radians());
    let normal = tilt * Vec3::Y;
    let mut world = ParryVehicleWorld::new(&physics);
    world.add_static(
        SharedShape::halfspace(normal.to_array().into()),
        Pose::IDENTITY,
        Surface::ASPHALT,
    );
    let input = VehicleInput {
        handbrake: 1.0,
        ..Default::default()
    };
    for yaw in [0.0, std::f32::consts::FRAC_PI_2] {
        let mut car = spawn(normal * 0.64, tilt * Quat::from_rotation_y(yaw), Vec3::ZERO);
        let start = car.chassis().position;
        for _ in 0..10 * VEHICLE_HZ {
            car.step(&world, input);
            let delta = car.chassis().position - start;
            let creep = (delta - normal * delta.dot(normal)).length();
            assert!(creep <= 0.05, "creep {creep} m, heading {yaw}");
        }
    }
}

#[test]
fn automatic_upshifts_with_the_threshold_at_the_limiter() {
    let mut def = definition();
    def.drivetrain.gearbox.upshift_rpm = def.drivetrain.engine.limiter_rpm;
    let physics = ParryPhysicsWorld::default();
    let world = floor(&physics);
    let mut car = Vehicle::new(
        def,
        ChassisState {
            position: Vec3::Y,
            ..Default::default()
        },
    )
    .unwrap();
    let mut last_shift = None;
    let mut checked_fifty = false;
    for tick in 0..10 * VEHICLE_HZ {
        let previous = car.gear();
        let gearbox = &car.definition().drivetrain.gearbox;
        let shaft = (car.wheels()[2].angular_speed + car.wheels()[3].angular_speed) * 0.5;
        let rpm = shaft
            * gearbox.forward_ratios[(previous - 1) as usize]
            * gearbox.final_drive
            * (60.0 / std::f32::consts::TAU);
        let downshift = gearbox.downshift_rpm;
        car.step(
            &world,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
        if car.gear() > previous {
            assert!(
                rpm >= downshift,
                "upshift from gear {previous} at {rpm} wheel-side RPM"
            );
        }
        if car.gear() != previous {
            if let Some(last_tick) = last_shift {
                assert!((tick - last_tick) as f32 / VEHICLE_HZ as f32 >= MIN_GEAR_TIME_S);
            }
            last_shift = Some(tick);
        }
        if !checked_fifty && car.chassis().linear_velocity.z >= 50.0 / 3.6 {
            assert!(car.gear() <= 2, "gear {} at 50 km/h", car.gear());
            checked_fifty = true;
        }
    }
    assert!(checked_fifty && last_shift.is_some() && car.gear() >= 2);
}

#[test]
fn locked_driven_wheels_share_speed_under_split_braking() {
    let mut def = definition();
    def.drivetrain.differential = Differential::Locked;
    def.drivetrain.drive = Drive::All;
    def.wheels[0].inertia *= 2.0;
    let physics = ParryPhysicsWorld::new([0.0; 3]);
    let world = ParryVehicleWorld::new(&physics);
    let mut car = Vehicle::new(def, ChassisState::default()).unwrap();
    for _ in 0..3 * VEHICLE_HZ {
        car.step(
            &world,
            VehicleInput {
                throttle: 1.0,
                ..Default::default()
            },
        );
    }
    let before = car.wheels()[0].angular_speed;
    assert!(before > 20.0);
    car.step(
        &world,
        VehicleInput {
            clutch: 1.0,
            handbrake: 0.2,
            ..Default::default()
        },
    );
    let speed = car.wheels()[0].angular_speed;
    assert!(speed < before);
    assert!(car
        .wheels()
        .iter()
        .all(|w| w.angular_speed.to_bits() == speed.to_bits()));
}

#[test]
fn overflowing_wheel_snapshot_cannot_mutate_vehicle() {
    let mut car = spawn(Vec3::Y, Quat::IDENTITY, Vec3::ZERO);
    let before = car.snapshot().state_hash();
    let mut state = serde_json::to_value(car.snapshot()).unwrap();
    state["wheels"][2]["angular_speed"] = f32::MAX.into();
    state["wheels"][3]["angular_speed"] = (-f32::MAX).into();
    assert!(car.restore(serde_json::from_value(state).unwrap()).is_err());
    assert_eq!(car.snapshot().state_hash(), before);
}

#[test]
fn same_material_on_a_new_collider_emits_contact() {
    let physics = ParryPhysicsWorld::default();
    let mut world = floor(&physics);
    world.add_static(
        SharedShape::cuboid(3.0, 0.05, 4.0),
        Pose::translation(0.0, 0.05, 10.0),
        Surface::ASPHALT,
    );
    let mut car = spawn(Vec3::Y * 0.65, Quat::IDENTITY, Vec3::Z * 4.0);
    let mut new_contact = false;
    for _ in 0..4 * VEHICLE_HZ {
        new_contact |= car
            .step(
                &world,
                VehicleInput {
                    throttle: 0.3,
                    ..Default::default()
                },
            )
            .iter()
            .any(|event| matches!(event, VehicleEvent::Contact { point, .. } if point.y > 0.09));
    }
    assert!(new_contact);
}

#[test]
fn rotating_chassis_resolves_wall_overlap() {
    let physics = ParryPhysicsWorld::new([0.0; 3]);
    let mut world = ParryVehicleWorld::new(&physics);
    world.add_static(
        SharedShape::halfspace([-1.0, 0.0, 0.0].into()),
        Pose::translation(1.05, 0.0, 0.0),
        Surface::ASPHALT,
    );
    let mut car = Vehicle::new(
        definition(),
        ChassisState {
            angular_momentum: Vec3::Y * 3400.0,
            ..Default::default()
        },
    )
    .unwrap();
    let mut impulse = false;
    for _ in 0..VEHICLE_HZ / 2 {
        impulse |= car.step(&world, VehicleInput::default()).iter().any(
            |event| matches!(event, VehicleEvent::Impulse { magnitude, .. } if *magnitude > 1.0),
        );
        let state = car.chassis();
        let x_max = state.position.x
            + (state.orientation * Vec3::X).x.abs() * 0.69
            + (state.orientation * Vec3::Z).x.abs() * 1.32;
        assert!(
            x_max < 1.055,
            "chassis corner entered the wall at x={x_max}"
        );
    }
    assert!(impulse);
}
