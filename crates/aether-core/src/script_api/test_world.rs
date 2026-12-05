//! Deterministic in-memory implementation for scripting tests and examples.

use super::*;
use std::collections::{BTreeSet, VecDeque};

pub const EVENT_CAPACITY: usize = 1024;
const ITEM_CAPACITY: usize = 4096;

#[derive(Clone, Debug, Default)]
pub struct TestEntity {
    pub name: String,
    pub tags: BTreeSet<String>,
    pub transform: Transform,
    pub components: BTreeMap<String, BTreeMap<String, Value>>,
    pub collider_radius: Option<f32>,
    pub impulse: Vec3,
}

struct Timer {
    entity: EntityId,
    due: u64,
    interval: Option<u32>,
    event: String,
}

pub struct TestWorld {
    pub entities: BTreeMap<EntityId, TestEntity>,
    pub logs: Vec<(EntityId, String)>,
    pub sounds: Vec<String>,
    pub weather: Option<String>,
    pub actions: BTreeMap<(EntityId, String), f32>,
    pub prefabs: BTreeMap<String, TestEntity>,
    pub definitions: BTreeMap<String, TestEntity>,
    next_entity: u64,
    next_timer: u32,
    tick: u64,
    seed: u64,
    variables: BTreeMap<String, Value>,
    listeners: BTreeMap<String, BTreeSet<EntityId>>,
    events: VecDeque<Event>,
    timers: BTreeMap<TimerId, Timer>,
}

impl Default for TestWorld {
    fn default() -> Self {
        Self::new(0)
    }
}

impl TestWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            entities: BTreeMap::new(),
            logs: Vec::new(),
            sounds: Vec::new(),
            weather: None,
            actions: BTreeMap::new(),
            prefabs: BTreeMap::new(),
            definitions: BTreeMap::new(),
            next_entity: 1,
            next_timer: 1,
            tick: 0,
            seed,
            variables: BTreeMap::new(),
            listeners: BTreeMap::new(),
            events: VecDeque::new(),
            timers: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, entity: TestEntity) -> WorldResult<EntityId> {
        validate_transform(entity.transform)?;
        if self.entities.len() >= ITEM_CAPACITY {
            return Err(WorldError("entity capacity exceeded".into()));
        }
        let id = EntityId(self.next_entity);
        self.next_entity = self.next_entity.checked_add(1).ok_or_else(capacity)?;
        self.entities.insert(id, entity);
        Ok(id)
    }

    pub fn advance_tick(&mut self) -> WorldResult<()> {
        let tick = self.tick.checked_add(1).ok_or_else(capacity)?;
        let due = self.timers.values().filter(|timer| timer.due <= tick);
        if self.events.len() + due.clone().count() > EVENT_CAPACITY {
            return Err(event_capacity());
        }
        if due.clone().any(|timer| {
            timer
                .interval
                .is_some_and(|interval| tick.checked_add(u64::from(interval)).is_none())
        }) {
            return Err(capacity());
        }
        self.tick = tick;
        self.timers.retain(|id, timer| {
            if timer.due > tick {
                return true;
            }
            self.events.push_back(Event {
                entity: timer.entity,
                name: timer.event.clone(),
                payload: Value::Integer(i64::from(id.0)),
            });
            if let Some(interval) = timer.interval {
                timer.due = tick + u64::from(interval);
                true
            } else {
                false
            }
        });
        Ok(())
    }

    /// Snapshot the queue so deliveries produced by a hook wait for the next pump.
    pub fn drain_events(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    fn get(&self, id: EntityId) -> WorldResult<&TestEntity> {
        self.entities.get(&id).ok_or_else(|| missing(id))
    }

    fn get_mut(&mut self, id: EntityId) -> WorldResult<&mut TestEntity> {
        self.entities.get_mut(&id).ok_or_else(|| missing(id))
    }
}

fn capacity() -> WorldError {
    WorldError("world capacity exceeded".into())
}

fn event_capacity() -> WorldError {
    WorldError("event queue capacity exceeded".into())
}

fn missing(entity: EntityId) -> WorldError {
    WorldError(format!("unknown entity {}", entity.0))
}

impl ScriptWorld for TestWorld {
    fn entity_exists(&self, entity: EntityId) -> bool {
        self.entities.contains_key(&entity)
    }

    fn find_entity(&self, name: &str) -> Option<EntityId> {
        self.entities
            .iter()
            .find_map(|(&id, entity)| (entity.name == name).then_some(id))
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        self.entities
            .iter()
            .filter_map(|(&id, entity)| entity.tags.contains(tag).then_some(id))
            .collect()
    }

    fn transform(&self, entity: EntityId) -> WorldResult<Transform> {
        Ok(self.get(entity)?.transform)
    }

    fn set_transform(&mut self, entity: EntityId, transform: Transform) -> WorldResult<()> {
        validate_transform(transform)?;
        self.get_mut(entity)?.transform = transform;
        Ok(())
    }

    fn read_field(&self, entity: EntityId, component: &str, field: &str) -> WorldResult<Value> {
        self.get(entity)?
            .components
            .get(component)
            .and_then(|fields| fields.get(field))
            .cloned()
            .ok_or_else(|| WorldError(format!("unknown field {component}.{field}")))
    }

    fn write_field(
        &mut self,
        entity: EntityId,
        component: &str,
        field: &str,
        value: Value,
    ) -> WorldResult<()> {
        let current = self
            .get_mut(entity)?
            .components
            .get_mut(component)
            .and_then(|fields| fields.get_mut(field))
            .ok_or_else(|| WorldError(format!("unknown field {component}.{field}")))?;
        if std::mem::discriminant(current) != std::mem::discriminant(&value) {
            return Err(WorldError(format!("wrong type for {component}.{field}")));
        }
        *current = value;
        Ok(())
    }

    fn spawn(
        &mut self,
        kind: DefinitionKind,
        definition: &str,
        transform: Transform,
    ) -> WorldResult<EntityId> {
        let catalog = match kind {
            DefinitionKind::Prefab => &self.prefabs,
            DefinitionKind::Entity => &self.definitions,
        };
        let mut entity = catalog
            .get(definition)
            .cloned()
            .ok_or_else(|| WorldError(format!("unknown definition {definition}")))?;
        entity.transform = transform;
        self.insert(entity)
    }

    fn despawn(&mut self, entity: EntityId) -> WorldResult<()> {
        self.entities
            .remove(&entity)
            .ok_or_else(|| missing(entity))?;
        self.clear_script_schedule(entity);
        self.actions.retain(|(id, _), _| *id != entity);
        Ok(())
    }

    fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> WorldResult<Option<RayHit>> {
        finite_vec(origin)?;
        let direction = direction
            .try_normalize()
            .ok_or_else(|| WorldError("invalid ray direction".into()))?;
        validate_radius(max_distance)?;
        let mut nearest: Option<RayHit> = None;
        for (&id, entity) in &self.entities {
            let Some(radius) = entity.collider_radius else {
                continue;
            };
            let offset = origin - Vec3::from_array(entity.transform.translation);
            let b = offset.dot(direction);
            let discriminant = b * b - offset.length_squared() + radius * radius;
            if discriminant < 0.0 {
                continue;
            }
            let half_chord = discriminant.sqrt();
            let mut distance = -b - half_chord;
            if distance < 0.0 {
                distance = -b + half_chord;
            }
            if distance >= 0.0
                && distance <= max_distance
                && nearest.as_ref().is_none_or(|hit| distance < hit.distance)
            {
                nearest = Some(RayHit {
                    entity: id,
                    position: origin + distance * direction,
                    normal: (offset + distance * direction).normalize_or_zero(),
                    distance,
                });
            }
        }
        Ok(nearest)
    }

    fn overlap(&self, center: Vec3, radius: f32) -> WorldResult<Vec<EntityId>> {
        finite_vec(center)?;
        validate_radius(radius)?;
        Ok(self
            .entities
            .iter()
            .filter_map(|(&id, entity)| {
                let collider = entity.collider_radius?;
                let position = Vec3::from_array(entity.transform.translation);
                (position.distance_squared(center) <= (radius + collider).powi(2)).then_some(id)
            })
            .collect())
    }

    fn emit(&mut self, name: &str, payload: Value) -> WorldResult<()> {
        let Some(subscribers) = self.listeners.get(name) else {
            return Ok(());
        };
        if self.events.len() + subscribers.len() > EVENT_CAPACITY {
            return Err(event_capacity());
        }
        self.events.extend(subscribers.iter().map(|&entity| Event {
            entity,
            name: name.to_owned(),
            payload: payload.clone(),
        }));
        Ok(())
    }

    fn listen(&mut self, entity: EntityId, name: &str) -> WorldResult<()> {
        self.get(entity)?;
        if !self.listeners.contains_key(name) && self.listeners.len() >= ITEM_CAPACITY {
            return Err(capacity());
        }
        self.listeners
            .entry(name.to_owned())
            .or_default()
            .insert(entity);
        Ok(())
    }

    fn set_timer(
        &mut self,
        entity: EntityId,
        ticks: u32,
        repeating: bool,
        event: &str,
    ) -> WorldResult<TimerId> {
        self.get(entity)?;
        if ticks == 0 {
            return Err(WorldError("timer interval must be positive".into()));
        }
        if self.timers.len() >= EVENT_CAPACITY {
            return Err(capacity());
        }
        let due = self
            .tick
            .checked_add(u64::from(ticks))
            .ok_or_else(capacity)?;
        let id = TimerId(self.next_timer);
        self.next_timer = self.next_timer.checked_add(1).ok_or_else(capacity)?;
        self.timers.insert(
            id,
            Timer {
                entity,
                due,
                interval: repeating.then_some(ticks),
                event: event.to_owned(),
            },
        );
        Ok(id)
    }

    fn cancel_timer(&mut self, entity: EntityId, timer: TimerId) -> bool {
        self.timers
            .get(&timer)
            .is_some_and(|entry| entry.entity == entity)
            && self.timers.remove(&timer).is_some()
    }

    fn clear_script_schedule(&mut self, entity: EntityId) {
        self.listeners.retain(|_, subscribers| {
            subscribers.remove(&entity);
            !subscribers.is_empty()
        });
        self.timers.retain(|_, timer| timer.entity != entity);
        self.events.retain(|event| event.entity != entity);
    }

    fn game_var(&self, name: &str) -> Value {
        self.variables.get(name).cloned().unwrap_or(Value::Nil)
    }

    fn set_game_var(&mut self, name: &str, value: Value) -> WorldResult<()> {
        if value == Value::Nil {
            self.variables.remove(name);
        } else {
            if !self.variables.contains_key(name) && self.variables.len() >= ITEM_CAPACITY {
                return Err(capacity());
            }
            self.variables.insert(name.to_owned(), value);
        }
        Ok(())
    }

    fn input_action(&self, entity: EntityId, action: &str) -> f32 {
        self.actions
            .get(&(entity, action.to_owned()))
            .copied()
            .unwrap_or(0.0)
    }

    fn log(&mut self, entity: EntityId, message: &str) -> WorldResult<()> {
        if self.logs.len() >= ITEM_CAPACITY {
            return Err(capacity());
        }
        self.logs.push((entity, message.to_owned()));
        Ok(())
    }

    fn random(&mut self) -> f64 {
        // SplitMix64, with the leading 53 bits mapped exactly into a binary64.
        self.seed = self.seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn apply_impulse(&mut self, entity: EntityId, impulse: Vec3) -> WorldResult<()> {
        let body = self.get_mut(entity)?;
        body.impulse = finite_vec(body.impulse + impulse)?;
        Ok(())
    }

    fn play_sound(&mut self, preset: &str) -> WorldResult<()> {
        if self.sounds.len() >= ITEM_CAPACITY {
            return Err(capacity());
        }
        self.sounds.push(preset.to_owned());
        Ok(())
    }

    fn set_weather(&mut self, preset: &str) -> WorldResult<()> {
        self.weather = Some(preset.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_timers_cannot_permanently_stall_tick() {
        let mut world = TestWorld::default();
        let owner = world.insert(TestEntity::default()).unwrap();
        for _ in 0..EVENT_CAPACITY {
            world.set_timer(owner, 1, false, "due").unwrap();
        }
        assert!(world.set_timer(owner, 1, false, "excess").is_err());
        world.advance_tick().unwrap();
        let events = world.drain_events();
        assert_eq!(events.len(), EVENT_CAPACITY);
        assert!(events.iter().all(|event| event.name == "due"));
        world.set_timer(owner, 1, false, "after").unwrap();
        world.advance_tick().unwrap();
        assert_eq!(world.drain_events()[0].name, "after");
    }

    #[test]
    fn typed_fields_spatial_queries_and_validation() {
        let mut world = TestWorld::default();
        let body = world
            .insert(TestEntity {
                name: "body".into(),
                tags: ["solid".to_owned()].into(),
                collider_radius: Some(1.0),
                components: [("Stats".into(), [("hp".into(), Value::Integer(4))].into())].into(),
                ..TestEntity::default()
            })
            .unwrap();
        assert_eq!(world.find_entity("body"), Some(body));
        assert_eq!(world.entities_with_tag("solid"), [body]);
        assert!(world
            .write_field(body, "Stats", "hp", Value::Bool(false))
            .is_err());
        assert_eq!(
            world.read_field(body, "Stats", "hp").unwrap(),
            Value::Integer(4)
        );
        let hit = world
            .raycast(Vec3::X * 3.0, -Vec3::X, 3.0)
            .unwrap()
            .unwrap();
        assert_eq!((hit.entity, hit.distance, hit.normal), (body, 2.0, Vec3::X));
        assert_eq!(world.overlap(Vec3::X * 2.0, 1.0).unwrap(), [body]);
        assert!(world.overlap(Vec3::X * 2.1, 1.0).unwrap().is_empty());
        assert!(world.translate(body, Vec3::splat(f32::INFINITY)).is_err());
        assert_eq!(world.transform(body).unwrap(), Transform::default());
    }

    #[test]
    fn timers_use_ticks_and_despawn_cleans_pending_work() {
        let mut world = TestWorld::default();
        let owner = world.insert(TestEntity::default()).unwrap();
        let other = world.insert(TestEntity::default()).unwrap();
        world.listen(owner, "signal").unwrap();
        let timer = world.set_timer(owner, 2, true, "timer").unwrap();
        assert!(!world.cancel_timer(other, timer));
        world.advance_tick().unwrap();
        assert!(world.drain_events().is_empty());
        world.advance_tick().unwrap();
        assert_eq!(
            world.drain_events(),
            [Event {
                entity: owner,
                name: "timer".into(),
                payload: Value::Integer(i64::from(timer.0)),
            }]
        );
        world.emit("signal", Value::Bool(true)).unwrap();
        world.despawn(owner).unwrap();
        world.advance_tick().unwrap();
        world.advance_tick().unwrap();
        assert!(world.drain_events().is_empty());
        assert!(!world.entity_exists(owner));
    }
}
