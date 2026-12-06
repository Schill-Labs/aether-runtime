//! Deterministic typed-key blackboard with schema validation and change tracking.

use crate::math::{EntityId, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

/// Declared value type for a blackboard key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardType {
    /// Boolean flag.
    Bool,
    /// Signed 64-bit integer.
    Int,
    /// Finite 32-bit floating-point scalar.
    Float,
    /// UTF-8 text value.
    String,
    /// 3D vector `[x, y, z]` with finite components.
    Vec3,
    /// Canonical 64-bit entity identifier.
    Entity,
}

impl fmt::Display for BlackboardType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Float => "float",
            Self::String => "string",
            Self::Vec3 => "vec3",
            Self::Entity => "entity",
        })
    }
}

/// Tagged runtime value stored inside a [`Blackboard`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum BlackboardValue {
    /// Boolean flag.
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// Finite 32-bit floating-point scalar.
    Float(f32),
    /// UTF-8 string.
    String(String),
    /// 3D vector `[x, y, z]`.
    Vec3(Vec3),
    /// Canonical entity id.
    Entity(EntityId),
}

impl BlackboardValue {
    /// Return the runtime [`BlackboardType`] of this value.
    pub const fn value_type(&self) -> BlackboardType {
        match self {
            Self::Bool(_) => BlackboardType::Bool,
            Self::Int(_) => BlackboardType::Int,
            Self::Float(_) => BlackboardType::Float,
            Self::String(_) => BlackboardType::String,
            Self::Vec3(_) => BlackboardType::Vec3,
            Self::Entity(_) => BlackboardType::Entity,
        }
    }

    /// True if all numeric components are finite.
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Float(v) => v.is_finite(),
            Self::Vec3(v) => v.is_finite(),
            _ => true,
        }
    }

    /// Convert a numeric or boolean value to `f32` for comparisons and utility considerations.
    pub fn as_number(&self) -> Option<f32> {
        match *self {
            Self::Float(v) => Some(v),
            Self::Int(v) => Some(v as f32),
            Self::Bool(v) => Some(if v { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Truthiness for `is_true` / `is_false` guards.
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(v) => *v,
            Self::Int(v) => *v != 0,
            Self::Float(v) => *v != 0.0,
            Self::String(s) => !s.is_empty(),
            Self::Vec3(v) => v.length_squared() > 0.0,
            Self::Entity(e) => e.0 != 0,
        }
    }
}

impl fmt::Display for BlackboardValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(v) => write!(f, "{v}"),
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v:.3}"),
            Self::String(s) => write!(f, "{s:?}"),
            Self::Vec3(v) => write!(f, "{v}"),
            Self::Entity(e) => write!(f, "{e}"),
        }
    }
}

/// Compile-time typed key for strongly typed Rust access to a [`Blackboard`].
#[derive(Debug)]
pub struct TypedKey<T: BlackboardValueType> {
    name: &'static str,
    _marker: PhantomData<fn() -> T>,
}

impl<T: BlackboardValueType> Copy for TypedKey<T> {}

impl<T: BlackboardValueType> Clone for TypedKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: BlackboardValueType> TypedKey<T> {
    /// Define a compile-time typed blackboard key.
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }

    /// Underlying string key name.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Declared [`BlackboardType`] of this key.
    pub const fn value_type(self) -> BlackboardType {
        T::VALUE_TYPE
    }
}

/// Marker and conversion trait for Rust types stored via [`TypedKey`].
pub trait BlackboardValueType: Sized {
    /// Corresponding [`BlackboardType`].
    const VALUE_TYPE: BlackboardType;
    /// Wrap into a [`BlackboardValue`].
    fn into_bb_value(self) -> BlackboardValue;
    /// Extract from a [`BlackboardValue`] reference.
    fn from_bb_value(value: &BlackboardValue) -> Option<Self>;
}

impl BlackboardValueType for bool {
    const VALUE_TYPE: BlackboardType = BlackboardType::Bool;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::Bool(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match *value {
            BlackboardValue::Bool(v) => Some(v),
            _ => None,
        }
    }
}

impl BlackboardValueType for i64 {
    const VALUE_TYPE: BlackboardType = BlackboardType::Int;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::Int(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match *value {
            BlackboardValue::Int(v) => Some(v),
            _ => None,
        }
    }
}

impl BlackboardValueType for f32 {
    const VALUE_TYPE: BlackboardType = BlackboardType::Float;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::Float(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match *value {
            BlackboardValue::Float(v) => Some(v),
            _ => None,
        }
    }
}

impl BlackboardValueType for String {
    const VALUE_TYPE: BlackboardType = BlackboardType::String;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::String(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match value {
            BlackboardValue::String(v) => Some(v.clone()),
            _ => None,
        }
    }
}

impl BlackboardValueType for Vec3 {
    const VALUE_TYPE: BlackboardType = BlackboardType::Vec3;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::Vec3(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match *value {
            BlackboardValue::Vec3(v) => Some(v),
            _ => None,
        }
    }
}

impl BlackboardValueType for EntityId {
    const VALUE_TYPE: BlackboardType = BlackboardType::Entity;
    fn into_bb_value(self) -> BlackboardValue {
        BlackboardValue::Entity(self)
    }
    fn from_bb_value(value: &BlackboardValue) -> Option<Self> {
        match *value {
            BlackboardValue::Entity(v) => Some(v),
            _ => None,
        }
    }
}

/// Serializable schema declaration for one blackboard key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlackboardKeyDecl {
    /// Key identifier (non-empty).
    pub key: String,
    /// Enforced runtime type.
    #[serde(rename = "type")]
    pub value_type: BlackboardType,
    /// Optional initial default value (must match `value_type`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<BlackboardValue>,
}

/// Errors produced when mutating or declaring keys on a [`Blackboard`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlackboardError {
    /// Key name was empty.
    EmptyKey,
    /// Attempted to write a value whose type conflicts with the declared schema.
    TypeMismatch {
        /// Key being written.
        key: String,
        /// Declared type for the key.
        expected: BlackboardType,
        /// Actual type supplied.
        found: BlackboardType,
    },
    /// Attempted to write a `NaN` or infinite float or vector.
    NonFiniteValue {
        /// Key being written.
        key: String,
    },
}

impl fmt::Display for BlackboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey => write!(f, "blackboard key name must not be empty"),
            Self::TypeMismatch {
                key,
                expected,
                found,
            } => write!(f, "blackboard key {key:?} expects {expected}, got {found}"),
            Self::NonFiniteValue { key } => {
                write!(f, "blackboard key {key:?} value must be finite")
            }
        }
    }
}

impl std::error::Error for BlackboardError {}

/// Deterministic key-value blackboard shared between perception, behavior trees, and utility AI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blackboard {
    schema: BTreeMap<String, BlackboardType>,
    values: BTreeMap<String, BlackboardValue>,
    key_revisions: BTreeMap<String, u64>,
    revision: u64,
}

impl Blackboard {
    /// Create an empty blackboard with no declared keys.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a blackboard pre-populated with declared key schemas and defaults.
    pub fn from_declarations(decls: &[BlackboardKeyDecl]) -> Result<Self, BlackboardError> {
        let mut bb = Self::new();
        for decl in decls {
            bb.declare(&decl.key, decl.value_type, decl.default.clone())?;
        }
        Ok(bb)
    }

    /// Declare a key's enforced type and optional default value.
    pub fn declare(
        &mut self,
        key: impl Into<String>,
        value_type: BlackboardType,
        default: Option<BlackboardValue>,
    ) -> Result<(), BlackboardError> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(BlackboardError::EmptyKey);
        }
        if let Some(ref val) = default {
            if val.value_type() != value_type {
                return Err(BlackboardError::TypeMismatch {
                    key,
                    expected: value_type,
                    found: val.value_type(),
                });
            }
            if !val.is_finite() {
                return Err(BlackboardError::NonFiniteValue { key });
            }
        }
        self.schema.insert(key.clone(), value_type);
        if let Some(val) = default {
            self.set(key, val)?;
        }
        Ok(())
    }

    /// Declare a compile-time [`TypedKey`] on this blackboard.
    pub fn declare_typed<T: BlackboardValueType>(
        &mut self,
        key: TypedKey<T>,
        default: Option<T>,
    ) -> Result<(), BlackboardError> {
        self.declare(
            key.name(),
            key.value_type(),
            default.map(BlackboardValueType::into_bb_value),
        )
    }

    /// Declared type for `key`, if any.
    pub fn declared_type(&self, key: &str) -> Option<BlackboardType> {
        self.schema.get(key).copied()
    }

    /// Current global mutation revision (incremented on every effective change).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Last revision at which `key` was written or cleared, if ever mutated.
    pub fn key_revision(&self, key: &str) -> Option<u64> {
        self.key_revisions.get(key).copied()
    }

    /// Keys whose value changed strictly after `since_revision`, in deterministic sorted order.
    pub fn changed_keys_since(&self, since_revision: u64) -> Vec<&str> {
        self.key_revisions
            .iter()
            .filter_map(|(k, &rev)| (rev > since_revision).then_some(k.as_str()))
            .collect()
    }

    /// Insert or update a value. Validates against declared schema and finiteness.
    pub fn set(
        &mut self,
        key: impl Into<String>,
        value: BlackboardValue,
    ) -> Result<(), BlackboardError> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(BlackboardError::EmptyKey);
        }
        if let Some(&expected) = self.schema.get(&key) {
            if value.value_type() != expected {
                return Err(BlackboardError::TypeMismatch {
                    key,
                    expected,
                    found: value.value_type(),
                });
            }
        }
        if !value.is_finite() {
            return Err(BlackboardError::NonFiniteValue { key });
        }
        let changed = self.values.get(&key) != Some(&value);
        if changed {
            self.revision = self.revision.saturating_add(1);
            self.key_revisions.insert(key.clone(), self.revision);
            self.values.insert(key, value);
        }
        Ok(())
    }

    /// Clear (unset) a key. Returns `true` if a value was previously present.
    pub fn clear(&mut self, key: &str) -> bool {
        if self.values.remove(key).is_some() {
            self.revision = self.revision.saturating_add(1);
            self.key_revisions.insert(key.to_string(), self.revision);
            true
        } else {
            false
        }
    }

    /// Set a compile-time [`TypedKey`].
    pub fn set_typed<T: BlackboardValueType>(
        &mut self,
        key: TypedKey<T>,
        value: T,
    ) -> Result<(), BlackboardError> {
        self.set(key.name(), value.into_bb_value())
    }

    /// Read a compile-time [`TypedKey`].
    pub fn get_typed<T: BlackboardValueType>(&self, key: TypedKey<T>) -> Option<T> {
        self.values.get(key.name()).and_then(T::from_bb_value)
    }

    /// Clear a compile-time [`TypedKey`].
    pub fn clear_typed<T: BlackboardValueType>(&mut self, key: TypedKey<T>) -> bool {
        self.clear(key.name())
    }

    /// Read raw [`BlackboardValue`] by key name.
    pub fn get(&self, key: &str) -> Option<&BlackboardValue> {
        self.values.get(key)
    }

    /// True if `key` currently holds a value.
    pub fn contains(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// Read a boolean value.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.values.get(key) {
            Some(BlackboardValue::Bool(v)) => Some(*v),
            _ => None,
        }
    }

    /// Read an integer value.
    pub fn get_int(&self, key: &str) -> Option<i64> {
        match self.values.get(key) {
            Some(BlackboardValue::Int(v)) => Some(*v),
            _ => None,
        }
    }

    /// Read a float value.
    pub fn get_float(&self, key: &str) -> Option<f32> {
        match self.values.get(key) {
            Some(BlackboardValue::Float(v)) => Some(*v),
            _ => None,
        }
    }

    /// Read a string slice value.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.values.get(key) {
            Some(BlackboardValue::String(v)) => Some(v.as_str()),
            _ => None,
        }
    }

    /// Read a `Vec3` value.
    pub fn get_vec3(&self, key: &str) -> Option<Vec3> {
        match self.values.get(key) {
            Some(BlackboardValue::Vec3(v)) => Some(*v),
            _ => None,
        }
    }

    /// Read an `EntityId` value.
    pub fn get_entity(&self, key: &str) -> Option<EntityId> {
        match self.values.get(key) {
            Some(BlackboardValue::Entity(v)) => Some(*v),
            _ => None,
        }
    }

    /// Read a float, int, or bool as `f32`.
    pub fn as_number(&self, key: &str) -> Option<f32> {
        self.values.get(key).and_then(BlackboardValue::as_number)
    }

    /// Iterate all currently stored entries in deterministic key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &BlackboardValue)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Render a deterministic human-readable dump for debugger tools.
    pub fn dump_text(&self) -> String {
        let mut out = format!("Blackboard (rev={}):\n", self.revision);
        if self.values.is_empty() {
            out.push_str("  <empty>\n");
            return out;
        }
        for (key, value) in &self.values {
            let rev = self.key_revisions.get(key).copied().unwrap_or(0);
            out.push_str(&format!(
                "  {key} ({}, r{rev}) = {value}\n",
                value.value_type()
            ));
        }
        out
    }
}

/// Data-driven predicate evaluated against a [`Blackboard`] by BT guards and conditions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BlackboardCondition {
    /// Passes when `key` is present in the blackboard.
    IsSet {
        /// Blackboard key name.
        key: String,
    },
    /// Passes when `key` is absent from the blackboard.
    IsUnset {
        /// Blackboard key name.
        key: String,
    },
    /// Passes when `key` holds a truthy value (`true`, non-zero, non-empty).
    IsTrue {
        /// Blackboard key name.
        key: String,
    },
    /// Passes when `key` is unset or holds a falsy value.
    IsFalse {
        /// Blackboard key name.
        key: String,
    },
    /// Exact typed equality check.
    Eq {
        /// Blackboard key name.
        key: String,
        /// Expected value.
        value: BlackboardValue,
    },
    /// Typed inequality check (also true if key is unset).
    Ne {
        /// Blackboard key name.
        key: String,
        /// Disallowed value.
        value: BlackboardValue,
    },
    /// Numeric `<` check (works on `Float`, `Int`, and `Bool`).
    Lt {
        /// Blackboard key name.
        key: String,
        /// Upper exclusive bound.
        value: f32,
    },
    /// Numeric `<=` check.
    Le {
        /// Blackboard key name.
        key: String,
        /// Upper inclusive bound.
        value: f32,
    },
    /// Numeric `>` check.
    Gt {
        /// Blackboard key name.
        key: String,
        /// Lower exclusive bound.
        value: f32,
    },
    /// Numeric `>=` check.
    Ge {
        /// Blackboard key name.
        key: String,
        /// Lower inclusive bound.
        value: f32,
    },
}

impl BlackboardCondition {
    /// Key inspected by this condition.
    pub fn key(&self) -> &str {
        match self {
            Self::IsSet { key }
            | Self::IsUnset { key }
            | Self::IsTrue { key }
            | Self::IsFalse { key }
            | Self::Eq { key, .. }
            | Self::Ne { key, .. }
            | Self::Lt { key, .. }
            | Self::Le { key, .. }
            | Self::Gt { key, .. }
            | Self::Ge { key, .. } => key.as_str(),
        }
    }

    /// Evaluate this condition deterministically against `bb`.
    pub fn evaluate(&self, bb: &Blackboard) -> bool {
        match self {
            Self::IsSet { key } => bb.contains(key),
            Self::IsUnset { key } => !bb.contains(key),
            Self::IsTrue { key } => bb.get(key).is_some_and(BlackboardValue::is_truthy),
            Self::IsFalse { key } => !bb.get(key).is_some_and(BlackboardValue::is_truthy),
            Self::Eq { key, value } => bb.get(key) == Some(value),
            Self::Ne { key, value } => bb.get(key) != Some(value),
            Self::Lt { key, value } => bb.as_number(key).is_some_and(|v| v < *value),
            Self::Le { key, value } => bb.as_number(key).is_some_and(|v| v <= *value),
            Self::Gt { key, value } => bb.as_number(key).is_some_and(|v| v > *value),
            Self::Ge { key, value } => bb.as_number(key).is_some_and(|v| v >= *value),
        }
    }
}

impl fmt::Display for BlackboardCondition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsSet { key } => write!(f, "{key} is_set"),
            Self::IsUnset { key } => write!(f, "{key} is_unset"),
            Self::IsTrue { key } => write!(f, "{key} is_true"),
            Self::IsFalse { key } => write!(f, "{key} is_false"),
            Self::Eq { key, value } => write!(f, "{key} == {value}"),
            Self::Ne { key, value } => write!(f, "{key} != {value}"),
            Self::Lt { key, value } => write!(f, "{key} < {value}"),
            Self::Le { key, value } => write!(f, "{key} <= {value}"),
            Self::Gt { key, value } => write!(f, "{key} > {value}"),
            Self::Ge { key, value } => write!(f, "{key} >= {value}"),
        }
    }
}
