use crate::script_api::{EntityId, Value};
use glam::{Quat, Vec3};
use mlua::{
    AnyUserData, Error, Lua, LuaSerdeExt, MetaMethod, Result, UserData, UserDataFields,
    UserDataMethods, Value as LuaValue, Vector,
};
use std::collections::BTreeMap;

const MAX_DEPTH: usize = 24;
const MAX_NODES: usize = 4096;
const MAX_BYTES: usize = 64 * 1024;
const EXACT_INTEGER: i64 = 1 << 53;

struct Entity(EntityId);

impl UserData for Entity {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|id| id.0 == this.0))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(this.0 .0.to_string())
        });
    }

    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("id", |_, this| Ok(this.0 .0.to_string()));
    }
}

struct WideInteger(i64);

impl UserData for WideInteger {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<Self>()
                .is_ok_and(|number| number.0 == this.0))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(this.0.to_string()));
    }

    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("decimal", |_, this| Ok(this.0.to_string()));
    }
}

struct Rotation(Quat);

impl UserData for Rotation {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("x", |_, this| Ok(this.0.x));
        fields.add_field_method_get("y", |_, this| Ok(this.0.y));
        fields.add_field_method_get("z", |_, this| Ok(this.0.z));
        fields.add_field_method_get("w", |_, this| Ok(this.0.w));
    }
}

pub(super) struct Codec<'a> {
    lua: &'a Lua,
    nodes: usize,
    bytes: usize,
}

impl<'a> Codec<'a> {
    pub(super) fn new(lua: &'a Lua) -> Self {
        Self {
            lua,
            nodes: MAX_NODES,
            bytes: MAX_BYTES,
        }
    }

    pub(super) fn decode(&mut self, value: LuaValue) -> Result<Value> {
        self.decode_at(value, 0)
    }

    pub(super) fn encode(&mut self, value: Value) -> Result<LuaValue> {
        self.encode_at(value, 0)
    }

    fn node(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::runtime("script value nesting limit exceeded"));
        }
        self.nodes = self
            .nodes
            .checked_sub(1)
            .ok_or_else(|| Error::runtime("script value node limit exceeded"))?;
        Ok(())
    }

    fn string(&mut self, length: usize) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_sub(length)
            .ok_or_else(|| Error::runtime("script value string size limit exceeded"))?;
        Ok(())
    }

    fn decode_at(&mut self, value: LuaValue, depth: usize) -> Result<Value> {
        self.node(depth)?;
        Ok(match value {
            LuaValue::Nil => Value::Nil,
            LuaValue::LightUserData(pointer) if pointer.0.is_null() => Value::Nil,
            LuaValue::Boolean(b) => Value::Bool(b),
            LuaValue::Integer(i) => Value::Integer(i as _),
            LuaValue::Number(n) if n.is_finite() => Value::Number(n),
            LuaValue::String(s) => {
                self.string(s.as_bytes().len())?;
                Value::String(s.to_str()?.to_string())
            }
            LuaValue::Vector(v) if Vec3::new(v.x(), v.y(), v.z()).is_finite() => {
                Value::Vec3(Vec3::new(v.x(), v.y(), v.z()))
            }
            LuaValue::UserData(ud) if ud.is::<Entity>() => Value::Entity(ud.borrow::<Entity>()?.0),
            LuaValue::UserData(ud) if ud.is::<WideInteger>() => {
                Value::Integer(ud.borrow::<WideInteger>()?.0)
            }
            LuaValue::UserData(ud) if ud.is::<Rotation>() => {
                Value::Quat(ud.borrow::<Rotation>()?.0)
            }
            LuaValue::Table(table) => {
                let marked_array = table
                    .metatable()
                    .is_some_and(|mt| mt == self.lua.array_metatable());
                let mut list = BTreeMap::new();
                let mut map = BTreeMap::new();
                for pair in table.pairs::<LuaValue, LuaValue>() {
                    let (key, value) = pair?;
                    match key {
                        LuaValue::String(key) if !marked_array && list.is_empty() => {
                            self.string(key.as_bytes().len())?;
                            map.insert(
                                key.to_str()?.to_string(),
                                self.decode_at(value, depth + 1)?,
                            );
                        }
                        LuaValue::Integer(index) if index > 0 && map.is_empty() => {
                            list.insert(index, self.decode_at(value, depth + 1)?);
                        }
                        _ => {
                            return Err(Error::runtime("expected a dense list or string-keyed map"))
                        }
                    }
                }
                if marked_array || !list.is_empty() {
                    if list.keys().copied().ne(1..=list.len() as mlua::Integer) {
                        return Err(Error::runtime("expected a dense list"));
                    }
                    Value::List(list.into_values().collect())
                } else {
                    Value::Map(map)
                }
            }
            _ => return Err(Error::runtime("unsupported or non-finite script value")),
        })
    }

    fn encode_at(&mut self, value: Value, depth: usize) -> Result<LuaValue> {
        self.node(depth)?;
        Ok(match value {
            Value::Nil if depth == 0 => LuaValue::Nil,
            Value::Nil => LuaValue::NULL,
            Value::Bool(b) => LuaValue::Boolean(b),
            Value::Integer(i) if (-EXACT_INTEGER..=EXACT_INTEGER).contains(&i) => {
                LuaValue::Number(i as f64)
            }
            Value::Integer(i) => LuaValue::UserData(self.lua.create_userdata(WideInteger(i))?),
            Value::Number(n) if n.is_finite() => LuaValue::Number(n),
            Value::String(s) => {
                self.string(s.len())?;
                LuaValue::String(self.lua.create_string(s)?)
            }
            Value::Vec3(v) if v.is_finite() => LuaValue::Vector(Vector::new(v.x, v.y, v.z)),
            Value::Quat(q) if q.is_finite() => {
                LuaValue::UserData(self.lua.create_userdata(Rotation(q))?)
            }
            Value::Entity(id) => LuaValue::UserData(self.lua.create_userdata(Entity(id))?),
            Value::List(values) => {
                if values.len() > self.nodes {
                    return Err(Error::runtime("script value node limit exceeded"));
                }
                let table = self.lua.create_table_with_capacity(values.len(), 0)?;
                table.set_metatable(Some(self.lua.array_metatable()))?;
                for (index, value) in values.into_iter().enumerate() {
                    table.raw_set(index + 1, self.encode_at(value, depth + 1)?)?;
                }
                LuaValue::Table(table)
            }
            Value::Map(values) => {
                if values.len() > self.nodes {
                    return Err(Error::runtime("script value node limit exceeded"));
                }
                let table = self.lua.create_table_with_capacity(0, values.len())?;
                for (key, value) in values {
                    self.string(key.len())?;
                    table.raw_set(key, self.encode_at(value, depth + 1)?)?;
                }
                LuaValue::Table(table)
            }
            _ => return Err(Error::runtime("non-finite world value")),
        })
    }
}
