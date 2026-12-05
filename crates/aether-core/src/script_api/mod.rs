//! Language-neutral scripting contract. The runtime owns all world state and time.

pub use crate::world_doc::{EntityId, Transform};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;
use std::fmt;

mod bindings;
pub mod gameplay;
mod generate;
pub mod physics_events;
pub mod sim_world;
pub mod test_world;
pub(crate) mod vm;
pub use bindings::Binding;
pub use gameplay::{GameplayRuntime, SimSystem, SystemContext, SystemPhase};
pub use generate::generate_api;
pub use sim_world::{GameplayState, ScriptDiagnostic, SimScriptWorld};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Number(f64),
    Integer(i64),
    String(String),
    Vec3(Vec3),
    Quat(Quat),
    Entity(EntityId),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldError(pub String);

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WorldError {}

pub type WorldResult<T> = Result<T, WorldError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimerId(pub u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub entity: EntityId,
    pub name: String,
    pub payload: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub entity: EntityId,
    pub position: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefinitionKind {
    Prefab,
    Entity,
}

pub trait ScriptWorld {
    fn entity_exists(&self, entity: EntityId) -> bool;
    fn find_entity(&self, name: &str) -> Option<EntityId>;
    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId>;
    fn transform(&self, entity: EntityId) -> WorldResult<Transform>;
    fn set_transform(&mut self, entity: EntityId, transform: Transform) -> WorldResult<()>;
    fn read_field(&self, entity: EntityId, component: &str, field: &str) -> WorldResult<Value>;
    fn write_field(
        &mut self,
        entity: EntityId,
        component: &str,
        field: &str,
        value: Value,
    ) -> WorldResult<()>;
    fn spawn(
        &mut self,
        kind: DefinitionKind,
        definition: &str,
        transform: Transform,
    ) -> WorldResult<EntityId>;
    fn despawn(&mut self, entity: EntityId) -> WorldResult<()>;
    fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> WorldResult<Option<RayHit>>;
    fn overlap(&self, center: Vec3, radius: f32) -> WorldResult<Vec<EntityId>>;
    fn emit(&mut self, name: &str, payload: Value) -> WorldResult<()>;
    fn listen(&mut self, entity: EntityId, name: &str) -> WorldResult<()>;
    fn set_timer(
        &mut self,
        entity: EntityId,
        ticks: u32,
        repeating: bool,
        event: &str,
    ) -> WorldResult<TimerId>;
    fn cancel_timer(&mut self, entity: EntityId, timer: TimerId) -> bool;
    fn clear_script_schedule(&mut self, entity: EntityId);
    fn game_var(&self, name: &str) -> Value;
    fn set_game_var(&mut self, name: &str, value: Value) -> WorldResult<()>;
    fn input_action(&self, entity: EntityId, action: &str) -> f32;
    fn log(&mut self, entity: EntityId, message: &str) -> WorldResult<()>;
    fn random(&mut self) -> f64;

    fn translate(&mut self, entity: EntityId, delta: Vec3) -> WorldResult<()> {
        let mut transform = self.transform(entity)?;
        transform.translation = (Vec3::from_array(transform.translation) + delta).to_array();
        validate_transform(transform)?;
        self.set_transform(entity, transform)
    }

    fn apply_impulse(&mut self, entity: EntityId, impulse: Vec3) -> WorldResult<()>;
    fn play_sound(&mut self, preset: &str) -> WorldResult<()>;
    fn set_weather(&mut self, preset: &str) -> WorldResult<()>;
}

pub fn validate_transform(transform: Transform) -> WorldResult<()> {
    let rotation = Quat::from_array(transform.rotation);
    if !Vec3::from_array(transform.translation).is_finite()
        || !Vec3::from_array(transform.scale).is_finite()
        || !rotation.is_finite()
        || !rotation.length_squared().is_finite()
        || rotation.length_squared() <= 1e-12
    {
        return Err(WorldError("invalid transform TRS".into()));
    }
    Ok(())
}

pub fn finite_vec(vector: Vec3) -> WorldResult<Vec3> {
    if vector.is_finite() {
        Ok(vector)
    } else {
        Err(WorldError("expected a finite vector".into()))
    }
}

pub fn validate_radius(radius: f32) -> WorldResult<()> {
    if radius.is_finite() && radius >= 0.0 {
        Ok(())
    } else {
        Err(WorldError("expected a finite, nonnegative distance".into()))
    }
}
