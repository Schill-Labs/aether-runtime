use super::*;

macro_rules! bindings {
    ($($variant:ident => $name:literal, [$($arg:literal),*], $result:literal, $doc:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Binding { $($variant),* }

        impl Binding {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
            }

            pub const fn signature(self) -> (&'static str, &'static [&'static str], &'static str, &'static str) {
                match self { $(Self::$variant => ($name, &[$($arg),*], $result, $doc)),* }
            }
        }
    };
}

bindings! {
    SelfEntity => "self", [], "Entity", "Get the entity that owns this script.";
    Exists => "entity_exists", ["entity: Entity"], "boolean", "Check whether an entity is live.";
    Find => "find_entity", ["name: string"], "Entity?", "Find the first live entity with an exact name.";
    Tagged => "entities_with_tag", ["tag: string"], "{Entity}", "Get live tagged entities in ID order.";
    GetTransform => "get_transform", ["entity: Entity"], "Transform", "Read local translation, rotation, and scale.";
    SetTransform => "set_transform", ["entity: Entity", "transform: Transform"], "()", "Write a finite local transform.";
    Translate => "translate", ["entity: Entity", "delta: vector"], "()", "Add to local translation.";
    ReadField => "read_field", ["entity: Entity", "component: string", "field: string"], "Value", "Read a registered component field.";
    WriteField => "write_field", ["entity: Entity", "component: string", "field: string", "value: Value"], "()", "Write a registered component field with its declared type.";
    SpawnPrefab => "spawn_prefab", ["definition: string", "transform: Transform"], "Entity", "Spawn from a prefab ID.";
    SpawnDefinition => "spawn_definition", ["definition: string", "transform: Transform"], "Entity", "Spawn from an entity definition ID.";
    Despawn => "despawn", ["entity: Entity"], "()", "Remove a live entity and cancel its pending deliveries.";
    Raycast => "raycast", ["origin: vector", "direction: vector", "distance: number"], "RayHit?", "Find the closest collision along a ray.";
    Overlap => "overlap", ["center: vector", "radius: number"], "{Entity}", "Find entities overlapping a sphere in ID order.";
    Listen => "listen", ["name: string"], "()", "Subscribe this entity to a named event.";
    Emit => "emit_event", ["name: string", "payload: Value"], "()", "Queue payload deliveries for subscribed entities.";
    SetTimer => "set_timer", ["ticks: number", "repeating: boolean", "event: string"], "number", "Schedule an event on this entity in positive simulation ticks.";
    CancelTimer => "cancel_timer", ["timer: number"], "boolean", "Cancel a timer owned by this entity, if it exists.";
    GetGameVar => "get_game_var", ["name: string"], "Value", "Read a session variable, or nil if missing.";
    SetGameVar => "set_game_var", ["name: string", "value: Value"], "()", "Write a session variable. Nil clears the key.";
    Input => "input_action", ["action: string"], "number", "Read this entity's current input action value.";
    Log => "log", ["message: string"], "()", "Write to the engine diagnostics.";
    Random => "random", [], "number", "Draw from the world's seeded stream in [0, 1).";
    Vec3 => "vec3", ["x: number", "y: number", "z: number"], "vector", "Construct a finite three-dimensional vector.";
    Quat => "quat", ["x: number", "y: number", "z: number", "w: number"], "Quat", "Construct a quaternion in XYZW order.";
    ApplyImpulse => "apply_impulse", ["entity: Entity", "impulse: vector"], "()", "Apply a finite impulse to an entity.";
    PlaySound => "play_sound", ["preset: string"], "()", "Play a sound preset.";
    SetWeather => "set_weather", ["preset: string"], "()", "Select a weather preset.";
}

impl Binding {
    pub fn call(
        self,
        world: &mut dyn ScriptWorld,
        owner: EntityId,
        args: &[Value],
    ) -> WorldResult<Value> {
        use Binding::*;
        use Value::{Bool, Entity, Integer, Nil, Number};
        let (name, parameters, ..) = self.signature();
        if args.len() != parameters.len() {
            return Err(WorldError(format!(
                "{name} expects {} argument(s)",
                parameters.len()
            )));
        }
        let entity = |index: usize| match &args[index] {
            Entity(id) => Ok(*id),
            _ => Err(expected("an entity")),
        };
        let string = |index: usize| match &args[index] {
            Value::String(text) => Ok(text.as_str()),
            _ => Err(expected("a string")),
        };
        let vector = |index: usize| match &args[index] {
            Value::Vec3(vector) => finite_vec(*vector),
            _ => Err(expected("a vector")),
        };
        let integer = |index: usize| match args[index] {
            Integer(n) => u32::try_from(n).map_err(|_| expected("an unsigned 32-bit integer")),
            _ => Err(expected("an unsigned 32-bit integer")),
        };
        let number = |index: usize| as_f32(&args[index]);
        let boolean = |index: usize| match args[index] {
            Bool(value) => Ok(value),
            _ => Err(expected("a boolean")),
        };
        let transform = |index: usize| as_transform(&args[index]);
        match self {
            SelfEntity => return Ok(Entity(owner)),
            Exists => return Ok(Bool(world.entity_exists(entity(0)?))),
            Find => return Ok(world.find_entity(string(0)?).map_or(Nil, Entity)),
            Tagged => return Ok(entity_list(world.entities_with_tag(string(0)?))),
            GetTransform => return world.transform(entity(0)?).map(transform_value),
            SetTransform => world.set_transform(entity(0)?, transform(1)?)?,
            Translate => world.translate(entity(0)?, vector(1)?)?,
            ReadField => return world.read_field(entity(0)?, string(1)?, string(2)?),
            WriteField => {
                let (id, component, field) = (entity(0)?, string(1)?, string(2)?);
                let mut value = args[3].clone();
                // Number-only languages can pass an integral literal to an f64 field.
                if let Integer(n) = value {
                    if matches!(world.read_field(id, component, field)?, Number(_)) {
                        value = Number(n as f64);
                    }
                }
                world.write_field(id, component, field, value)?;
            }
            SpawnPrefab | SpawnDefinition => {
                let kind = if self == SpawnPrefab {
                    DefinitionKind::Prefab
                } else {
                    DefinitionKind::Entity
                };
                return world.spawn(kind, string(0)?, transform(1)?).map(Entity);
            }
            Despawn => world.despawn(entity(0)?)?,
            Raycast => {
                let direction = vector(1)?;
                if direction.try_normalize().is_none() {
                    return Err(expected("a nonzero ray direction"));
                }
                let distance = number(2)?;
                validate_radius(distance)?;
                return Ok(world
                    .raycast(vector(0)?, direction, distance)?
                    .map_or(Nil, hit_value));
            }
            Overlap => {
                let radius = number(1)?;
                validate_radius(radius)?;
                return world.overlap(vector(0)?, radius).map(entity_list);
            }
            Listen => world.listen(owner, string(0)?)?,
            Emit => world.emit(string(0)?, args[1].clone())?,
            SetTimer => {
                let ticks = integer(0)?;
                if ticks == 0 {
                    return Err(expected("a positive timer interval"));
                }
                return world
                    .set_timer(owner, ticks, boolean(1)?, string(2)?)
                    .map(|id| Integer(i64::from(id.0)));
            }
            CancelTimer => return Ok(Bool(world.cancel_timer(owner, TimerId(integer(0)?)))),
            GetGameVar => return Ok(world.game_var(string(0)?)),
            SetGameVar => world.set_game_var(string(0)?, args[1].clone())?,
            Input => return Ok(Number(f64::from(world.input_action(owner, string(0)?)))),
            Log => world.log(owner, string(0)?)?,
            Random => return Ok(Number(world.random())),
            Vec3 => {
                return Ok(Value::Vec3(glam::Vec3::new(
                    number(0)?,
                    number(1)?,
                    number(2)?,
                )))
            }
            Quat => {
                return Ok(Value::Quat(glam::Quat::from_xyzw(
                    number(0)?,
                    number(1)?,
                    number(2)?,
                    number(3)?,
                )))
            }
            ApplyImpulse => world.apply_impulse(entity(0)?, vector(1)?)?,
            PlaySound => world.play_sound(string(0)?)?,
            SetWeather => world.set_weather(string(0)?)?,
        }
        Ok(Nil)
    }
}

fn expected(kind: &str) -> WorldError {
    WorldError(format!("expected {kind}"))
}

fn as_f32(value: &Value) -> WorldResult<f32> {
    let number = match value {
        Value::Number(n) => *n as f32,
        Value::Integer(n) => *n as f32,
        _ => return Err(expected("a number")),
    };
    if number.is_finite() {
        Ok(number)
    } else {
        Err(expected("a finite number"))
    }
}

fn entity_list(entities: Vec<EntityId>) -> Value {
    Value::List(entities.into_iter().map(Value::Entity).collect())
}

fn hit_value(hit: RayHit) -> Value {
    Value::Map(
        [
            ("entity".into(), Value::Entity(hit.entity)),
            ("position".into(), Value::Vec3(hit.position)),
            ("normal".into(), Value::Vec3(hit.normal)),
            ("distance".into(), Value::Number(f64::from(hit.distance))),
        ]
        .into(),
    )
}

pub fn transform_value(transform: Transform) -> Value {
    Value::Map(
        [
            (
                "translation".into(),
                Value::Vec3(Vec3::from_array(transform.translation)),
            ),
            (
                "rotation".into(),
                Value::Quat(Quat::from_array(transform.rotation)),
            ),
            (
                "scale".into(),
                Value::Vec3(Vec3::from_array(transform.scale)),
            ),
        ]
        .into(),
    )
}

fn as_transform(value: &Value) -> WorldResult<Transform> {
    if let Value::Map(map) = value {
        if let (
            Some(Value::Vec3(translation)),
            Some(Value::Quat(rotation)),
            Some(Value::Vec3(scale)),
        ) = (
            map.get("translation"),
            map.get("rotation"),
            map.get("scale"),
        ) {
            let transform = Transform {
                translation: translation.to_array(),
                rotation: rotation.to_array(),
                scale: scale.to_array(),
            };
            validate_transform(transform)?;
            return Ok(transform);
        }
    }
    Err(expected(
        "a transform with translation, rotation, and scale",
    ))
}
