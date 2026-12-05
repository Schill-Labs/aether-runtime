use super::bindings::transform_value;
use super::{Binding, EntityId, ScriptWorld, Transform, Value};
use crate::scripting::{ScriptHost, ScriptValue};
use glam::Vec3;
use std::collections::HashMap;

/// Runtime host for the original VM and LogicGraph bytecode.
pub struct ScriptWorldHost<'a> {
    world: &'a mut dyn ScriptWorld,
    owner: EntityId,
}

impl<'a> ScriptWorldHost<'a> {
    pub fn new(world: &'a mut dyn ScriptWorld, owner: EntityId) -> Self {
        Self { world, owner }
    }
}

fn binding_value(value: &ScriptValue) -> Value {
    match value {
        ScriptValue::Number(number) => {
            let number = f64::from(*number);
            if number.fract() == 0.0
                && ((-1i64 << 53) as f64..=(1i64 << 53) as f64).contains(&number)
            {
                Value::Integer(number as i64)
            } else {
                Value::Number(number)
            }
        }
        ScriptValue::Bool(value) => Value::Bool(*value),
        ScriptValue::Str(value) => Value::String(value.clone()),
        ScriptValue::World(value) => value.clone(),
    }
}

impl ScriptHost for ScriptWorldHost<'_> {
    fn call_native(
        &mut self,
        name: &str,
        args: &[ScriptValue],
        _vm_vars: &mut HashMap<String, f32>,
    ) -> Result<ScriptValue, String> {
        let id = |value: &ScriptValue| match value {
            ScriptValue::World(Value::Entity(entity)) => Value::Entity(*entity),
            value => Value::Entity(EntityId(u64::from(value.as_f32().max(0.0).round() as u32))),
        };
        let position = |x: &ScriptValue, y: &ScriptValue, z: &ScriptValue| {
            [x.as_f32(), y.as_f32(), z.as_f32()]
        };
        // These argument shapes are emitted by existing LogicGraph and VM source.
        let (binding, args, legacy) = match (name, args) {
            ("set_transform", [entity, x, y, z]) => (
                Binding::Translate,
                vec![id(entity), Value::Vec3(Vec3::from_array(position(x, y, z)))],
                true,
            ),
            ("apply_impulse", [entity, x, y, z]) => (
                Binding::ApplyImpulse,
                vec![id(entity), Value::Vec3(Vec3::from_array(position(x, y, z)))],
                true,
            ),
            ("spawn_prefab", [prefab, x, y, z]) => (
                Binding::SpawnPrefab,
                vec![
                    Value::String(prefab.as_str().unwrap_or("default").to_owned()),
                    transform_value(Transform {
                        translation: position(x, y, z),
                        ..Transform::default()
                    }),
                ],
                true,
            ),
            ("emit_event", [name]) => (
                Binding::Emit,
                vec![
                    Value::String(name.as_str().unwrap_or("event").to_owned()),
                    Value::Nil,
                ],
                true,
            ),
            (name, args) => (
                Binding::from_name(name)
                    .ok_or_else(|| format!("unknown native binding '{name}'"))?,
                args.iter().map(binding_value).collect(),
                matches!(name, "play_sound" | "set_weather"),
            ),
        };
        let result = binding
            .call(self.world, self.owner, &args)
            .map_err(|error| error.to_string())?;
        if legacy {
            return Ok(ScriptValue::Bool(true));
        }
        Ok(match result {
            Value::Bool(value) => ScriptValue::Bool(value),
            Value::String(value) => ScriptValue::Str(value),
            value => ScriptValue::World(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{LogicGraph, LogicTrigger};
    use crate::script_api::test_world::{TestEntity, TestWorld};
    use crate::scripting::{ScriptCompiler, ScriptVm, VmError};

    #[test]
    fn graph_and_native_calls_share_world_and_typed_results() {
        let mut world = TestWorld::default();
        let id = world.insert(TestEntity::default()).unwrap();
        world.listen(id, "changed").unwrap();
        let graph = LogicGraph::from_script_source(
            "on tick { set_transform(1, 2, 0, 0); emit_event(\"changed\"); }",
        )
        .unwrap();
        let graph = graph.compile_bytecode().unwrap();
        let native = ScriptCompiler::compile_source(
            "on tick { set_transform(self(), 1, 0, 0); translate(self(), vec3(1, 0, 0)); set_game_var(\"ready\", entity_exists(self())); }",
        ).unwrap();
        let bad = ScriptCompiler::compile_source("on tick { translate(self(), false); }").unwrap();
        let mut vm = ScriptVm::new();
        let mut host = ScriptWorldHost::new(&mut world, id);
        vm.run_trigger(&graph, &LogicTrigger::Tick, &mut host)
            .unwrap();
        vm.run_trigger(&native, &LogicTrigger::Tick, &mut host)
            .unwrap();
        assert!(matches!(
            vm.run_trigger(&bad, &LogicTrigger::Tick, &mut host),
            Err(VmError::HostError(_))
        ));
        assert_eq!(world.transform(id).unwrap().translation, [4.0, 0.0, 0.0]);
        assert_eq!(world.game_var("ready"), Value::Bool(true));
        assert_eq!(
            world.drain_events(),
            [crate::script_api::Event {
                entity: id,
                name: "changed".into(),
                payload: Value::Nil,
            }]
        );
    }
}
