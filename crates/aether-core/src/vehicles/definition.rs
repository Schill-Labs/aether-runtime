use std::{collections::BTreeSet, fmt, marker::PhantomData};

use glam::Vec3;
use schemars::{
    schema::{RootSchema, Schema, SingleOrVec},
    JsonSchema,
};
use serde::{
    de::{self, IgnoredAny, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::Value;

use super::{AxleDefinition, Differential, Drivetrain, Surface, TyreDefinition, WheelDefinition};

const MAX_LIST_ENTRIES: usize = 256;
pub(super) const MAX_WHEELS: usize = 64;
const LIST_LIMIT_ERROR: &str = "vehicle list limit:";

fn bounded_list<'de, D, T, const MAX: usize>(
    deserializer: D,
    field: &'static str,
) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T, const MAX: usize>(&'static str, PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for Bounded<T, MAX> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "a list of at most {MAX} entries")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut values = Vec::new();
            while values.len() < MAX {
                match seq.next_element()? {
                    Some(value) => values.push(value),
                    None => return Ok(values),
                }
            }
            if seq.next_element::<IgnoredAny>()?.is_some() {
                return Err(de::Error::custom(format_args!(
                    "{LIST_LIMIT_ERROR} {} must contain at most {MAX} entries",
                    self.0
                )));
            }
            Ok(values)
        }
    }
    deserializer.deserialize_seq(Bounded::<T, MAX>(field, PhantomData))
}

macro_rules! bounded_field {
    ($name:ident, $field:literal, $item:ty, $max:expr) => {
        pub(super) fn $name<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<$item>, D::Error> {
            bounded_list::<D, $item, $max>(d, $field)
        }
    };
}

bounded_field!(read_access, "access", AccessPoint, MAX_LIST_ENTRIES);
bounded_field!(
    read_surfaces,
    "surface_overrides",
    Surface,
    MAX_LIST_ENTRIES
);
bounded_field!(read_axles, "axles", AxleDefinition, MAX_WHEELS);
bounded_field!(read_wheels, "wheels", WheelDefinition, MAX_WHEELS);
bounded_field!(
    read_snapshot_wheels,
    "wheels",
    super::WheelState,
    MAX_WHEELS
);
bounded_field!(
    read_torque_curve,
    "drivetrain.engine.torque_curve",
    [f32; 2],
    MAX_LIST_ENTRIES
);
bounded_field!(
    read_forward_ratios,
    "drivetrain.gearbox.forward_ratios",
    f32,
    16
);

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChassisDefinition {
    #[schemars(range(min = 1, max = 1000000.0))]
    pub mass: f32,
    pub principal_inertia: [f32; 3],
    pub half_extents: [f32; 3],
    /// The local chassis collider center relative to the physical center of mass.
    pub collision_offset: [f32; 3],
    /// Aerodynamic drag coefficient times frontal area, in square meters.
    #[schemars(range(min = 0, max = 100))]
    pub drag_area: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccessPoint {
    pub enter: [f32; 3],
    pub exit: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VehicleDefinition {
    pub chassis: ChassisDefinition,
    pub tyres: TyreDefinition,
    /// One or two wheels per axle. Paired wheels must be on opposite sides at the same longitudinal position.
    #[serde(deserialize_with = "read_axles")]
    #[schemars(length(min = 1, max = 64))]
    pub axles: Vec<AxleDefinition>,
    /// Wheel mounts must span at least 0.1 m along the longitudinal axis.
    #[serde(deserialize_with = "read_wheels")]
    #[schemars(length(min = 2, max = 64))]
    pub wheels: Vec<WheelDefinition>,
    pub drivetrain: Drivetrain,
    #[schemars(range(min = 0, max = 1.2))]
    pub max_steer_radians: f32,
    #[serde(deserialize_with = "read_access")]
    #[schemars(length(min = 0, max = 256))]
    pub access: Vec<AccessPoint>,
    #[schemars(range(min = 0, max = 100))]
    pub wading_depth: f32,
    /// Surface IDs must be unique.
    #[serde(default)]
    #[serde(deserialize_with = "read_surfaces")]
    #[schemars(length(min = 0, max = 256))]
    pub surface_overrides: Vec<Surface>,
}

impl VehicleDefinition {
    pub fn schema() -> RootSchema {
        let mut schema = schemars::schema_for!(Self);
        let property = |kind: &str, field: &str| {
            schema.definitions[kind]
                .clone()
                .into_object()
                .object()
                .properties[field]
                .clone()
        };
        let range = |schema: Schema, minimum: f64, maximum: f64| {
            let mut schema = schema.into_object();
            let number = schema.number();
            number.minimum = Some(minimum);
            number.maximum = Some(maximum);
            Schema::Object(schema)
        };
        let mut updates = Vec::new();
        for (kind, field, min, max) in [
            ("AccessPoint", "enter", -100.0, 100.0),
            ("AccessPoint", "exit", -100.0, 100.0),
            ("ChassisDefinition", "principal_inertia", 0.1, 1e9),
            ("ChassisDefinition", "half_extents", 0.01, 100.0),
            ("ChassisDefinition", "collision_offset", -100.0, 100.0),
            ("WheelDefinition", "mount", -100.0, 100.0),
            ("Gearbox", "forward_ratios", 0.1, 30.0),
        ] {
            let mut field_schema = property(kind, field).into_object();
            let items = field_schema.array().items.as_mut().unwrap();
            if let SingleOrVec::Single(item) = items {
                **item = range((**item).clone(), min, max);
            }
            updates.push((kind, field, field_schema));
        }
        let mut curve = property("Engine", "torque_curve").into_object();
        if let Some(SingleOrVec::Single(knot)) = &mut curve.array().items {
            let mut knot_schema = knot.as_ref().clone().into_object();
            let items = &mut knot_schema.array().items;
            if let Some(SingleOrVec::Single(item)) = items {
                *items = Some(SingleOrVec::Vec(vec![
                    range((**item).clone(), 0.0, 3e4),
                    range((**item).clone(), 0.0, 1e5),
                ]));
            }
            **knot = Schema::Object(knot_schema);
        }
        updates.push(("Engine", "torque_curve", curve));
        for (kind, field, field_schema) in updates {
            if let Some(Schema::Object(object)) = schema.definitions.get_mut(kind) {
                object
                    .object()
                    .properties
                    .insert(field.into(), Schema::Object(field_schema));
            }
        }
        schema
    }

    pub fn from_json(file: &str, json: &str) -> Result<Self, String> {
        let definition: Self = serde_json::from_str(json).map_err(|error| {
            let message = error.to_string();
            if let Some(limit) = message.strip_prefix(LIST_LIMIT_ERROR) {
                return format!("{file}:{}", limit);
            }
            let field = serde_json::from_str::<Value>(json).ok().and_then(|value| {
                let schema = serde_json::to_value(Self::schema()).ok()?;
                invalid_field(&schema, &schema, &value, "")
            });
            match field {
                Some(field) => format!("{file}: {field}: {error}"),
                None => format!("{file}: {error}"),
            }
        })?;
        definition.validate(file)?;
        Ok(definition)
    }

    pub fn validate(&self, file: &str) -> Result<(), String> {
        fn range(file: &str, field: &str, value: f32, min: f32, max: f32) -> Result<(), String> {
            if (min..=max).contains(&value) {
                Ok(())
            } else {
                Err(format!(
                    "{file}: {field} must be finite and within [{min}, {max}]"
                ))
            }
        }
        let check = |field: &str, value, min, max| range(file, field, value, min, max);
        let vector = |field: &str, v: [f32; 3], min, max| {
            for (i, component) in v.into_iter().enumerate() {
                check(&format!("{field}[{i}]"), component, min, max)?;
            }
            Ok::<(), String>(())
        };
        check("chassis.mass", self.chassis.mass, 1.0, 1e6)?;
        vector(
            "chassis.principal_inertia",
            self.chassis.principal_inertia,
            0.1,
            1e9,
        )?;
        vector(
            "chassis.half_extents",
            self.chassis.half_extents,
            0.01,
            100.0,
        )?;
        vector(
            "chassis.collision_offset",
            self.chassis.collision_offset,
            -100.0,
            100.0,
        )?;
        check("chassis.drag_area", self.chassis.drag_area, 0.0, 100.0)?;
        check("max_steer_radians", self.max_steer_radians, 0.0, 1.2)?;
        check("wading_depth", self.wading_depth, 0.0, 100.0)?;

        if !(2..=MAX_WHEELS).contains(&self.wheels.len()) {
            return Err(format!(
                "{file}: wheels must contain between 2 and {MAX_WHEELS} entries"
            ));
        }
        if self.axles.is_empty() || self.axles.len() > self.wheels.len() {
            return Err(format!(
                "{file}: axles must be nonempty and at most the wheel count"
            ));
        }
        for (i, axle) in self.axles.iter().enumerate() {
            check(&format!("axles[{i}].steer"), axle.steer, -1.0, 1.0)?;
            check(
                &format!("axles[{i}].anti_roll_rate"),
                axle.anti_roll_rate,
                0.0,
                1e7,
            )?;
            let wheels: Vec<_> = self.wheels.iter().filter(|wheel| wheel.axle == i).collect();
            if wheels.is_empty()
                || wheels.len() > 2
                || (wheels.len() == 2 && wheels[0].mount[0] * wheels[1].mount[0] >= 0.0)
            {
                return Err(format!(
                    "{file}: axles[{i}] requires one wheel or one wheel on each side"
                ));
            }
            if wheels
                .iter()
                .any(|wheel| wheel.mount[2] != wheels[0].mount[2])
            {
                return Err(format!(
                    "{file}: axles[{i}] has unequal longitudinal wheel mounts"
                ));
            }
        }
        for (i, wheel) in self.wheels.iter().enumerate() {
            let prefix = format!("wheels[{i}]");
            if wheel.axle >= self.axles.len() {
                return Err(format!(
                    "{file}: {prefix}.axle references an undefined axle"
                ));
            }
            vector(&format!("{prefix}.mount"), wheel.mount, -100.0, 100.0)?;
            for (field, value, min, max) in [
                ("radius", wheel.radius, 0.03, 10.0),
                ("inertia", wheel.inertia, 0.005, 1e6),
                (
                    "suspension.rest_length",
                    wheel.suspension.rest_length,
                    0.01,
                    10.0,
                ),
                (
                    "suspension.bump_travel",
                    wheel.suspension.bump_travel,
                    0.001,
                    wheel.suspension.rest_length,
                ),
                (
                    "suspension.droop_travel",
                    wheel.suspension.droop_travel,
                    0.001,
                    5.0,
                ),
                (
                    "suspension.spring_rate",
                    wheel.suspension.spring_rate,
                    1.0,
                    1e7,
                ),
                (
                    "suspension.damper_rate",
                    wheel.suspension.damper_rate,
                    0.0,
                    1e6,
                ),
                ("suspension.bump_rate", wheel.suspension.bump_rate, 0.0, 1e7),
            ] {
                check(&format!("{prefix}.{field}"), value, min, max)?;
            }
        }
        let (front, rear) = self.wheelbase_bounds();
        if front - rear < 0.1 {
            return Err(format!(
                "{file}: wheels[].mount[2] must span at least 0.1 m"
            ));
        }
        for (name, curve) in [
            ("longitudinal", self.tyres.longitudinal),
            ("lateral", self.tyres.lateral),
        ] {
            check(
                &format!("tyres.{name}.stiffness"),
                curve.stiffness,
                0.01,
                100.0,
            )?;
            check(&format!("tyres.{name}.shape"), curve.shape, 0.1, 2.0)?;
            check(&format!("tyres.{name}.peak"), curve.peak, 0.01, 5.0)?;
            check(
                &format!("tyres.{name}.curvature"),
                curve.curvature,
                -3.0,
                1.0,
            )?;
        }
        check("tyres.reference_load", self.tyres.reference_load, 1.0, 1e7)?;
        check("tyres.load_exponent", self.tyres.load_exponent, 0.1, 1.0)?;
        check(
            "tyres.rolling_resistance",
            self.tyres.rolling_resistance,
            0.0,
            0.4,
        )?;
        for (field, count) in [
            ("access", self.access.len()),
            ("surface_overrides", self.surface_overrides.len()),
        ] {
            if count > MAX_LIST_ENTRIES {
                return Err(format!(
                    "{file}: {field} must contain at most {MAX_LIST_ENTRIES} entries"
                ));
            }
        }
        let mut surface_ids = BTreeSet::new();
        for (i, override_) in self.surface_overrides.iter().enumerate() {
            if !surface_ids.insert(override_.id) {
                return Err(format!("{file}: surface_overrides[{i}].id is duplicated"));
            }
            check(
                &format!("surface_overrides[{i}].grip"),
                override_.grip,
                0.0,
                5.0,
            )?;
            check(
                &format!("surface_overrides[{i}].rolling_multiplier"),
                override_.rolling_multiplier,
                0.0,
                10.0,
            )?;
        }
        for (i, access) in self.access.iter().enumerate() {
            vector(&format!("access[{i}].enter"), access.enter, -100.0, 100.0)?;
            vector(&format!("access[{i}].exit"), access.exit, -100.0, 100.0)?;
        }
        self.validate_power(file)
    }

    fn validate_power(&self, file: &str) -> Result<(), String> {
        let power = &self.drivetrain;
        let engine = &power.engine;
        let gearbox = &power.gearbox;
        let base = |field: &str, v: f32, min: f32, max: f32| {
            if (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(format!(
                    "{file}: drivetrain.{field} must be finite and within [{min}, {max}]"
                ))
            }
        };
        for (field, value, min, max) in [
            ("engine.idle_rpm", engine.idle_rpm, 100.0, 1e4),
            (
                "engine.limiter_rpm",
                engine.limiter_rpm,
                engine.idle_rpm + 100.0,
                3e4,
            ),
            ("engine.inertia", engine.inertia, 0.01, 100.0),
            ("engine.coast_torque", engine.coast_torque, 0.0, 1e4),
            ("gearbox.final_drive", gearbox.final_drive, 0.1, 30.0),
            ("gearbox.reverse_ratio", gearbox.reverse_ratio, 0.1, 30.0),
            ("gearbox.efficiency", gearbox.efficiency, 0.1, 1.0),
            ("gearbox.shift_time", gearbox.shift_time, 0.005, 5.0),
            (
                "gearbox.upshift_rpm",
                gearbox.upshift_rpm,
                engine.idle_rpm + 1.0,
                engine.limiter_rpm,
            ),
            (
                "gearbox.downshift_rpm",
                gearbox.downshift_rpm,
                engine.idle_rpm,
                gearbox.upshift_rpm - 1.0,
            ),
            ("clutch_capacity", power.clutch_capacity, 0.0, 1e5),
            ("brake_torque", power.brake_torque, 0.0, 1e6),
            ("handbrake_torque", power.handbrake_torque, 0.0, 1e6),
        ] {
            base(field, value, min, max)?;
        }
        if let Differential::LimitedSlip { bias } = power.differential {
            base("differential.limited_slip.bias", bias, 0.0, 1.0)?;
        }
        if !(1..=16).contains(&gearbox.forward_ratios.len()) {
            return Err(format!(
                "{file}: drivetrain.gearbox.forward_ratios requires 1 to 16 ratios"
            ));
        }
        let mut previous = 30.0;
        for (i, &ratio) in gearbox.forward_ratios.iter().enumerate() {
            base(
                &format!("gearbox.forward_ratios[{i}]"),
                ratio,
                0.1,
                previous,
            )?;
            previous = ratio;
        }
        if !(2..=MAX_LIST_ENTRIES).contains(&engine.torque_curve.len()) {
            return Err(format!(
                "{file}: drivetrain.engine.torque_curve requires 2 to {MAX_LIST_ENTRIES} knots"
            ));
        }
        let mut previous = -1.0;
        for (i, &[rpm, torque]) in engine.torque_curve.iter().enumerate() {
            base(
                &format!("engine.torque_curve[{i}][0]"),
                rpm,
                (previous + 0.01_f32).max(0.0),
                engine.limiter_rpm,
            )?;
            base(&format!("engine.torque_curve[{i}][1]"), torque, 0.0, 1e5)?;
            previous = rpm;
        }
        Ok(())
    }

    pub(super) fn wheelbase_bounds(&self) -> (f32, f32) {
        let mut front = f32::NEG_INFINITY;
        let mut rear = f32::INFINITY;
        for wheel in &self.wheels {
            front = front.max(wheel.mount[2]);
            rear = rear.min(wheel.mount[2]);
        }
        (front, rear)
    }
}

pub(super) fn sane_position(v: Vec3) -> bool {
    v.is_finite() && v.abs().max_element() <= 1e9
}

// Serde reports a source location. On structural errors in valid JSON, use
// the generated schema to add the name of the property at fault.
fn invalid_field(root: &Value, schema: &Value, value: &Value, path: &str) -> Option<String> {
    if let Some(reference) = schema["$ref"]
        .as_str()
        .and_then(|reference| reference.strip_prefix('#'))
    {
        return invalid_field(root, root.pointer(reference)?, value, path);
    }
    let mismatch = match schema["type"].as_str() {
        Some("object") => !value.is_object(),
        Some("array") => !value.is_array(),
        Some("number") => !value.is_number(),
        Some("integer") => !value.is_i64() && !value.is_u64(),
        Some("string") => !value.is_string(),
        Some("boolean") => !value.is_boolean(),
        _ => false,
    };
    let invalid_number = value.as_f64().is_some_and(|value| {
        schema["minimum"].as_f64().is_some_and(|min| value < min)
            || schema["maximum"].as_f64().is_some_and(|max| value > max)
            || (schema["format"].as_str() == Some("uint32") && value > f64::from(u32::MAX))
    });
    if mismatch
        || invalid_number
        || schema["enum"]
            .as_array()
            .is_some_and(|choices| !choices.contains(value))
    {
        return Some(path.to_owned());
    }
    if let Some(choices) = schema["oneOf"]
        .as_array()
        .or_else(|| schema["anyOf"].as_array())
    {
        if choices
            .iter()
            .all(|choice| invalid_field(root, choice, value, path).is_some())
        {
            return Some(path.to_owned());
        }
    }
    if let Some(fields) = value.as_object() {
        let field_path = |name: &str| {
            if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}.{name}")
            }
        };
        if let Some(required) = schema["required"].as_array() {
            for name in required.iter().filter_map(Value::as_str) {
                if !fields.contains_key(name) {
                    return Some(field_path(name));
                }
            }
        }
        for (name, value) in fields {
            if let Some(child) = schema["properties"].get(name) {
                if let Some(field) = invalid_field(root, child, value, &field_path(name)) {
                    return Some(field);
                }
            } else if schema["additionalProperties"] == Value::Bool(false) {
                return Some(field_path(name));
            }
        }
    }
    if let Some(items) = value.as_array() {
        if schema["minItems"]
            .as_u64()
            .is_some_and(|n| items.len() < n as usize)
            || schema["maxItems"]
                .as_u64()
                .is_some_and(|n| items.len() > n as usize)
        {
            return Some(path.to_owned());
        }
        for (i, item) in items.iter().enumerate() {
            let child = schema["items"].get(i).unwrap_or(&schema["items"]);
            if let Some(field) = invalid_field(root, child, item, &format!("{path}[{i}]")) {
                return Some(field);
            }
        }
    }
    None
}
