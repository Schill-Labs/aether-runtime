//! Sandboxed Luau instances and lifecycle dispatch through `ScriptWorld`.

mod project;
#[cfg(test)]
mod tests;
mod values;

pub use project::ScriptProject;

use self::project::{module_path, validate_replacement, Sources};
use self::values::Codec;
use crate::script_api::{Binding, EntityId, Event, ScriptWorld};
use mlua::{
    ChunkMode, Error, Function, IntoLuaMulti, Lua, LuaOptions, LuaSerdeExt, MultiValue, StdLib,
    Table, Value, VmState,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

const DISPATCH: &str = "aether.world_dispatch";
const REQUIRE_FACTORY: &str = r#"
    return function(load, environment, cache)
        return function(name)
            return load(name, environment, cache)
        end
    end
"#;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Luau interrupt checkpoints counted across one load or lifecycle call.
    pub interrupts_per_call: u32,
    pub memory_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            interrupts_per_call: 20_000,
            memory_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Configuration,
    Syntax,
    Runtime,
    InstructionBudget,
    MemoryLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub path: String,
    pub line: usize,
    pub kind: ErrorKind,
    pub message: String,
}

impl ScriptError {
    fn configuration(path: &str, message: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            line: 1,
            kind: ErrorKind::Configuration,
            message: message.into(),
        }
    }

    fn from_lua(error: Error, path: &str, line: usize) -> Self {
        let mut cause = &error;
        let mut callback_location = None;
        loop {
            if let Some(budget) = cause.downcast_ref::<BudgetExceeded>() {
                return Self {
                    path: budget.path.as_deref().unwrap_or(path).to_owned(),
                    line: budget.line.unwrap_or(line),
                    kind: ErrorKind::InstructionBudget,
                    message: budget.to_string(),
                };
            }
            if let Error::CallbackError { traceback, .. } = cause {
                callback_location = source_location(traceback).or(callback_location);
            }
            let Some(parent) = cause.parent() else { break };
            cause = parent;
        }
        let (kind, location) = match cause {
            Error::MemoryError(_) => (ErrorKind::MemoryLimit, None),
            Error::SyntaxError { message, .. } => (ErrorKind::Syntax, source_location(message)),
            Error::RuntimeError(message) => (
                ErrorKind::Runtime,
                message
                    .rsplit_once("\nstack traceback:")
                    .and_then(|(_, trace)| source_location(trace)),
            ),
            _ => (ErrorKind::Runtime, None),
        };
        let message = error.to_string();
        let (path, line) = location
            .or(callback_location)
            .unwrap_or_else(|| (path.to_owned(), line));
        Self {
            path,
            line,
            kind,
            message,
        }
    }
}

fn source_location(trace: &str) -> Option<(String, usize)> {
    trace.lines().find_map(|line| {
        let (source, rest) = line.trim_start().split_once(".luau:")?;
        let source = source.strip_prefix('@').unwrap_or(source);
        let number = rest
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        Some((module_path(&format!("{source}.luau")).ok()?, number))
    })
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.message)
    }
}

impl std::error::Error for ScriptError {}

#[derive(Debug)]
struct BudgetExceeded {
    path: Option<String>,
    line: Option<usize>,
}

impl fmt::Display for BudgetExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Luau instruction budget exhausted")
    }
}

impl std::error::Error for BudgetExceeded {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReloadReport {
    pub preserved_state: Vec<EntityId>,
    pub reset_state: Vec<EntityId>,
}

#[derive(Default)]
struct Hooks {
    start: Option<Function>,
    tick: Option<Function>,
    event: Option<Function>,
    destroy: Option<Function>,
}

struct Module {
    table: Table,
    hooks: Hooks,
    dependencies: Arc<Mutex<BTreeSet<String>>>,
    preserve_state: bool,
}

struct Instance {
    path: String,
    module: Module,
    lua: Lua,
    remaining: Arc<AtomicU32>,
    limit: u32,
    started: bool,
}

impl Instance {
    fn new(path: String, sources: &Sources, limits: Limits) -> Result<Self, ScriptError> {
        let remaining = Arc::new(AtomicU32::new(limits.interrupts_per_call));
        let make = || {
            let libs = StdLib::TABLE
                | StdLib::STRING
                | StdLib::UTF8
                | StdLib::BIT
                | StdLib::MATH
                | StdLib::BUFFER
                | StdLib::VECTOR;
            let lua = Lua::new_with(libs, LuaOptions::default())?;
            lua.set_memory_limit(limits.memory_bytes)?;
            let globals = lua.globals();
            // Prevent untrusted code from hiding limit errors or replacing its environment.
            for name in [
                "_G",
                "collectgarbage",
                "gcinfo",
                "getfenv",
                "setfenv",
                "loadstring",
                "loadfile",
                "dofile",
                "require",
                "pcall",
                "xpcall",
                "print",
                "debug",
                "os",
                "io",
                "package",
                "coroutine",
                "newproxy",
                "tostring",
            ] {
                globals.raw_set(name, Value::Nil)?;
            }
            let math: Table = globals.raw_get("math")?;
            math.raw_set("random", Value::Nil)?;
            math.raw_set("randomseed", Value::Nil)?;
            let strings: Table = globals.raw_get("string")?;
            let format: Function = strings.raw_get("format")?;
            strings.raw_set(
                "format",
                lua.create_function(move |_, args: MultiValue| {
                    if let Some(Value::String(pattern)) = args.front() {
                        let bytes = pattern.as_bytes();
                        if has_value_format(&bytes)
                            && args.iter().skip(1).any(|value| {
                                !matches!(
                                    value,
                                    Value::Nil
                                        | Value::Boolean(_)
                                        | Value::Integer(_)
                                        | Value::Number(_)
                                        | Value::String(_)
                                        | Value::Vector(_)
                                )
                            })
                        {
                            return Err(Error::runtime(
                                "address-dependent formatting is unavailable",
                            ));
                        }
                    }
                    format.call::<Value>(args)
                })?,
            )?;
            let array = lua.array_metatable();
            array.raw_set("__metatable", "aether list")?;
            array.set_readonly(true);

            let api = lua.create_table()?;
            for &binding in Binding::ALL {
                let (name, _, _, _) = binding.signature();
                let func = lua.create_function(move |lua, args: MultiValue| {
                    let dispatch = lua
                        .named_registry_value::<Option<Function>>(DISPATCH)?
                        .ok_or_else(|| {
                            Error::runtime("world bindings are available only in lifecycle hooks")
                        })?;
                    let mut args = args;
                    args.push_front(Value::Integer(binding as mlua::Integer));
                    dispatch.call::<MultiValue>(args)
                })?;
                api.raw_set(name, func)?;
            }
            api.set_readonly(true);
            globals.raw_set("aether", api)?;
            lua.sandbox(true)?;

            let budget = Arc::clone(&remaining);
            lua.set_interrupt(move |lua| {
                if let Some(left) = budget.load(Relaxed).checked_sub(1) {
                    budget.store(left, Relaxed);
                    return Ok(VmState::Continue);
                }
                let location = lua.inspect_stack(0, |frame| {
                    let source = frame
                        .source()
                        .source
                        .and_then(|source| source.strip_prefix('@').map(str::to_owned));
                    (source, frame.current_line())
                });
                let (path, line) = location.unwrap_or_default();
                Err(Error::external(BudgetExceeded { path, line }))
            });
            Ok(lua)
        };
        let lua = make().map_err(|error| ScriptError::from_lua(error, &path, 1))?;
        let module = Self::load(&lua, sources, &path)?;
        Ok(Self {
            path,
            module,
            lua,
            remaining,
            limit: limits.interrupts_per_call,
            started: false,
        })
    }

    fn load(lua: &Lua, sources: &Sources, path: &str) -> Result<Module, ScriptError> {
        let load = || {
            let dependencies = Arc::new(Mutex::new(BTreeSet::new()));
            let modules = Arc::clone(&dependencies);
            let sources = Arc::clone(sources);
            let environment = lua.create_table()?;
            let metatable = lua.create_table()?;
            metatable.raw_set("__index", lua.globals())?;
            metatable.raw_set("__metatable", "aether script environment")?;
            environment.set_metatable(Some(metatable))?;
            let cache = lua.create_table()?;
            let loader = lua.create_function(
                move |lua, (name, environment, cache): (mlua::String, Table, Table)| {
                    let path = module_path(&name.to_str()?).map_err(Error::external)?;
                    load_module(lua, &sources, &modules, &path, environment, cache)
                },
            )?;
            let factory: Function = lua
                .load(REQUIRE_FACTORY)
                .set_name("=aether require")
                .eval()?;
            let require: Function = factory.call((loader, environment.clone(), cache))?;
            environment.raw_set("require", require.clone())?;
            environment.set_readonly(true);
            let table: Table = require.call(path)?;
            let hooks = Hooks {
                start: table.raw_get("on_start")?,
                tick: table.raw_get("on_tick")?,
                event: table.raw_get("on_event")?,
                destroy: table.raw_get("on_destroy")?,
            };
            if table.raw_get::<Option<Table>>("state")?.is_none() {
                table.raw_set("state", lua.create_table()?)?;
            }
            let preserve_state = table
                .raw_get::<Option<bool>>("preserve_state")?
                .unwrap_or(true);
            Ok(Module {
                table,
                hooks,
                dependencies,
                preserve_state,
            })
        };
        load().map_err(|error| ScriptError::from_lua(error, path, 1))
    }

    fn stage(&self, sources: &Sources) -> Result<Module, ScriptError> {
        self.remaining.store(self.limit, Relaxed);
        let next = Self::load(&self.lua, sources, &self.path)?;
        if next.preserve_state {
            let keep = || {
                next.table
                    .raw_set("state", self.module.table.raw_get::<Table>("state")?)
            };
            keep().map_err(|error| ScriptError::from_lua(error, &self.path, 1))?;
        }
        Ok(next)
    }

    fn call<A: IntoLuaMulti>(
        &self,
        world: &mut dyn ScriptWorld,
        owner: EntityId,
        function: &Function,
        args: A,
    ) -> Result<(), ScriptError> {
        self.remaining.store(self.limit, Relaxed);
        self.lua
            .scope(|scope| {
                let dispatch = scope.create_function_mut(|lua, mut args: MultiValue| {
                    let Some(Value::Integer(index)) = args.pop_front() else {
                        return Err(Error::runtime("missing binding index"));
                    };
                    let binding = Binding::ALL
                        .get(index as usize)
                        .ok_or_else(|| Error::runtime("invalid binding index"))?;
                    let mut codec = Codec::new(lua);
                    let args = args
                        .into_iter()
                        .map(|arg| codec.decode(arg))
                        .collect::<mlua::Result<Vec<_>>>()?;
                    let result = binding.call(world, owner, &args).map_err(Error::external)?;
                    if binding.signature().2 == "()" {
                        Ok(MultiValue::new())
                    } else {
                        Ok(MultiValue::from_vec(vec![Codec::new(lua).encode(result)?]))
                    }
                })?;
                self.lua.set_named_registry_value(DISPATCH, dispatch)?;
                let result = function.call::<()>(args);
                let clear = self.lua.unset_named_registry_value(DISPATCH);
                result.and(clear)
            })
            .map_err(|error| {
                let info = function.info();
                let path = info
                    .source
                    .as_deref()
                    .and_then(|source| source.strip_prefix('@'))
                    .unwrap_or(&self.path);
                ScriptError::from_lua(error, path, info.line_defined.unwrap_or(1))
            })
    }
}

fn has_value_format(pattern: &[u8]) -> bool {
    let mut bytes = pattern.iter();
    while let Some(&byte) = bytes.next() {
        if byte == b'%' && bytes.next() == Some(&b'*') {
            return true;
        }
    }
    false
}

fn load_module(
    lua: &Lua,
    sources: &Sources,
    dependencies: &Mutex<BTreeSet<String>>,
    path: &str,
    environment: Table,
    cache: Table,
) -> mlua::Result<Value> {
    match cache.raw_get::<Value>(path)? {
        Value::Nil => {}
        Value::LightUserData(pointer) if pointer.0.is_null() => {
            return Err(Error::runtime(format!("cyclic require of {path}")));
        }
        value => return Ok(value),
    }
    let source = sources
        .read()
        .map_err(|_| Error::runtime("script source lock poisoned"))?
        .get(path)
        .cloned()
        .ok_or_else(|| Error::runtime(format!("unknown script module {path}")))?;
    cache.raw_set(path, Value::NULL)?;
    let result = lua
        .load(source.as_bytes())
        .set_name(format!("@{path}"))
        .set_mode(ChunkMode::Text)
        .set_environment(environment)
        .eval::<Value>();
    match result {
        Ok(value) if !matches!(value, Value::Nil) => {
            cache.raw_set(path, value.clone())?;
            dependencies
                .lock()
                .map_err(|_| Error::runtime("script dependency lock poisoned"))?
                .insert(path.to_owned());
            Ok(value)
        }
        result => {
            cache.raw_set(path, Value::Nil)?;
            Err(result
                .err()
                .unwrap_or_else(|| Error::runtime(format!("{path} must return a module value"))))
        }
    }
}

pub struct LuauRuntime {
    instances: BTreeMap<EntityId, Instance>,
    sources: Sources,
    limits: Limits,
}

impl LuauRuntime {
    pub fn new(project: ScriptProject, limits: Limits) -> Result<Self, ScriptError> {
        if limits.interrupts_per_call == 0 || limits.memory_bytes == 0 {
            return Err(ScriptError::configuration(
                "<runtime>",
                "script limits must be positive",
            ));
        }
        Ok(Self {
            instances: BTreeMap::new(),
            sources: project.into_sources(),
            limits,
        })
    }

    pub fn attach(&mut self, entity: EntityId, path: &str) -> Result<(), ScriptError> {
        let path = module_path(path)?;
        if self.instances.contains_key(&entity) {
            return Err(ScriptError::configuration(
                &path,
                "entity already has a script",
            ));
        }
        let instance = Instance::new(path, &self.sources, self.limits)?;
        self.instances.insert(entity, instance);
        Ok(())
    }

    pub fn start(
        &mut self,
        world: &mut dyn ScriptWorld,
        entity: EntityId,
    ) -> Result<(), ScriptError> {
        let Some(instance) = self.instances.get_mut(&entity) else {
            return Ok(());
        };
        if instance.started {
            return Ok(());
        }
        let result = if world.entity_exists(entity) {
            instance
                .module
                .hooks
                .start
                .as_ref()
                .map_or(Ok(()), |hook| instance.call(world, entity, hook, ()))
        } else {
            Err(ScriptError::configuration(
                &instance.path,
                "script entity is no longer live",
            ))
        };
        if result.is_err() {
            self.instances.remove(&entity);
            world.clear_script_schedule(entity);
            return result;
        }
        instance.started = true;
        self.reconcile(world, entity, result)
    }

    pub fn tick(
        &mut self,
        world: &mut dyn ScriptWorld,
        entity: EntityId,
        dt: f64,
    ) -> Result<(), ScriptError> {
        let Some(instance) = self.instances.get(&entity) else {
            return Ok(());
        };
        if !instance.started || !world.entity_exists(entity) {
            return self.reconcile(world, entity, Ok(()));
        }
        if !dt.is_finite() || dt < 0.0 {
            return Err(ScriptError::configuration(
                &instance.path,
                "invalid simulation tick delta",
            ));
        }
        let result = instance
            .module
            .hooks
            .tick
            .as_ref()
            .map_or(Ok(()), |hook| instance.call(world, entity, hook, dt));
        self.reconcile(world, entity, result)
    }

    pub fn tick_all(
        &mut self,
        world: &mut dyn ScriptWorld,
        dt: f64,
    ) -> Vec<(EntityId, ScriptError)> {
        let ids: Vec<_> = self.instances.keys().copied().collect();
        ids.into_iter()
            .filter_map(|id| self.tick(world, id, dt).err().map(|error| (id, error)))
            .collect()
    }

    pub fn event(&mut self, world: &mut dyn ScriptWorld, event: Event) -> Result<(), ScriptError> {
        let entity = event.entity;
        let Some(instance) = self.instances.get(&entity) else {
            return Ok(());
        };
        if !instance.started || !world.entity_exists(entity) {
            return self.reconcile(world, entity, Ok(()));
        }
        let result = instance.module.hooks.event.as_ref().map_or(Ok(()), |hook| {
            let payload = Codec::new(&instance.lua)
                .encode(event.payload)
                .map_err(|error| ScriptError::from_lua(error, &instance.path, 1))?;
            instance.call(world, entity, hook, (event.name, payload))
        });
        self.reconcile(world, entity, result)
    }

    pub fn destroy(
        &mut self,
        world: &mut dyn ScriptWorld,
        entity: EntityId,
    ) -> Result<(), ScriptError> {
        let Some(instance) = self.instances.remove(&entity) else {
            return Ok(());
        };
        let result = instance
            .module
            .hooks
            .destroy
            .as_ref()
            .filter(|_| instance.started)
            .map_or(Ok(()), |hook| instance.call(world, entity, hook, ()));
        world.clear_script_schedule(entity);
        result
    }

    fn reconcile(
        &mut self,
        world: &mut dyn ScriptWorld,
        entity: EntityId,
        result: Result<(), ScriptError>,
    ) -> Result<(), ScriptError> {
        if world.entity_exists(entity) {
            result
        } else {
            result.and(self.destroy(world, entity))
        }
    }

    /// Stage all instances that have loaded the edited file. A failed edit leaves them live.
    pub fn reload_file(
        &mut self,
        path: &str,
        source: impl Into<Arc<str>>,
    ) -> Result<ReloadReport, ScriptError> {
        let path = module_path(path)?;
        let source = source.into();
        let source_lock_error = || ScriptError::configuration(&path, "script source lock poisoned");
        let previous = {
            let mut sources = self.sources.write().map_err(|_| source_lock_error())?;
            validate_replacement(&sources, &path, &source)?;
            sources.insert(path.clone(), source)
        };
        let mut staged = Vec::new();
        for (&id, instance) in &self.instances {
            let affected = instance
                .module
                .dependencies
                .lock()
                .map_err(|_| ScriptError::configuration(&path, "script dependency lock poisoned"))
                .map(|loaded| loaded.contains(&path));
            let next = affected
                .and_then(|affected| affected.then(|| instance.stage(&self.sources)).transpose());
            match next {
                Ok(Some(module)) => staged.push((id, module)),
                Ok(None) => {}
                Err(error) => {
                    let mut sources = self.sources.write().map_err(|_| source_lock_error())?;
                    if let Some(previous) = previous {
                        sources.insert(path, previous);
                    } else {
                        sources.remove(&path);
                    }
                    return Err(error);
                }
            }
        }
        let mut report = ReloadReport::default();
        for (id, module) in staged {
            if module.preserve_state {
                report.preserved_state.push(id);
            } else {
                report.reset_state.push(id);
            }
            self.instances
                .get_mut(&id)
                .expect("staged instance exists")
                .module = module;
        }
        Ok(report)
    }
}
