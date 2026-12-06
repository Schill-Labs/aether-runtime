//! Flat key-path data store and MVVM-style data binding for HUD widgets.
//!
//! Widgets bind to dotted paths such as `player.health`, `player.max_health`, `vehicle.rpm`,
//! or `weapon.ammo` without direct references to gameplay entities. All storage uses `BTreeMap`
//! and `BTreeSet` for deterministic iteration and change tracking.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::types::Color;

/// Typed value stored in [`DataStore`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum DataValue {
    /// Boolean flag (visibility, toggle state, status effect active).
    Bool(bool),
    /// Signed 64-bit integer (ammo count, gear, lap, score, stack count).
    Int(i64),
    /// 64-bit floating-point scalar (health, cooldown remaining, speed, spread).
    Float(f64),
    /// UTF-8 string (objective text, speaker name, weapon name, loc key).
    Text(String),
    /// 2D vector (minimap player position, crosshair recoil offset).
    Vec2([f32; 2]),
    /// RGBA color override (rarity tint, team color, alert color).
    Color(Color),
    /// Ordered list of values (inventory items, minimap blips, stat rows).
    List(Vec<DataValue>),
}

/// Coarse expected value type used for validation (`AE-HUD-0102`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedType {
    /// Numeric (`Int` or `Float`).
    Number,
    /// Boolean (`Bool`).
    Bool,
    /// Text (`Text` or any scalar convertible to text).
    Text,
    /// 2D vector (`Vec2`).
    Vec2,
    /// Color (`Color`).
    Color,
    /// List (`List`).
    List,
}

impl DataValue {
    /// Convert numeric values (`Float`, `Int`, or `Bool` -> 0/1) to `f64`.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Convert numeric value to `f32`.
    #[inline]
    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|v| v as f32)
    }

    /// Convert integer value (`Int` or truncated `Float`).
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            Self::Float(v) => Some(*v as i64),
            Self::Bool(b) => Some(if *b { 1 } else { 0 }),
            _ => None,
        }
    }

    /// Convert to boolean (`Bool`, or non-zero numeric, or non-empty text).
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(v) => Some(*v != 0),
            Self::Float(v) => Some(v.abs() > f64::EPSILON),
            Self::Text(s) => Some(!s.is_empty()),
            _ => None,
        }
    }

    /// Borrow string value if [`DataValue::Text`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Extract 2D vector if [`DataValue::Vec2`].
    pub fn as_vec2(&self) -> Option<[f32; 2]> {
        match self {
            Self::Vec2(v) => Some(*v),
            _ => None,
        }
    }

    /// Extract color if [`DataValue::Color`].
    pub fn as_color(&self) -> Option<Color> {
        match self {
            Self::Color(c) => Some(*c),
            _ => None,
        }
    }

    /// True if this value satisfies `expected`.
    pub fn matches_expected(&self, expected: ExpectedType) -> bool {
        match expected {
            ExpectedType::Number => matches!(self, Self::Int(_) | Self::Float(_)),
            ExpectedType::Bool => matches!(self, Self::Bool(_)),
            ExpectedType::Text => {
                matches!(
                    self,
                    Self::Text(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_)
                )
            }
            ExpectedType::Vec2 => matches!(self, Self::Vec2(_)),
            ExpectedType::Color => matches!(self, Self::Color(_)),
            ExpectedType::List => matches!(self, Self::List(_)),
        }
    }

    /// Format value with optional format specifier (`.0`, `.1`, `.2`, `%`).
    pub fn format_with(&self, spec: Option<&str>) -> String {
        match (self, spec) {
            (Self::Float(v), Some(".0")) => format!("{v:.0}"),
            (Self::Float(v), Some(".1")) => format!("{v:.1}"),
            (Self::Float(v), Some(".2")) => format!("{v:.2}"),
            (Self::Float(v), Some("%")) => format!("{:.0}%", v * 100.0),
            (Self::Float(v), _) => {
                if (v - v.round()).abs() < 1e-4 {
                    format!("{:.0}", v)
                } else {
                    format!("{v:.1}")
                }
            }
            (Self::Int(v), Some("%")) => format!("{v}%"),
            (Self::Int(v), _) => v.to_string(),
            (Self::Bool(b), _) => b.to_string(),
            (Self::Text(s), _) => s.clone(),
            (Self::Vec2([x, y]), _) => format!("{x:.1}, {y:.1}"),
            (Self::Color(c), _) => format!(
                "#{:02X}{:02X}{:02X}",
                (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (c.b.clamp(0.0, 1.0) * 255.0).round() as u8
            ),
            (Self::List(items), _) => format!("[{} items]", items.len()),
        }
    }
}

/// Comparison operator used by threshold bindings and data-driven widget state transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `>=`
    Ge,
    /// `>`
    Gt,
}

impl CompareOp {
    /// Evaluate comparison on two finite floats.
    #[inline]
    pub fn eval(self, lhs: f64, rhs: f64) -> bool {
        match self {
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Eq => (lhs - rhs).abs() <= 1e-6,
            Self::Ne => (lhs - rhs).abs() > 1e-6,
            Self::Ge => lhs >= rhs,
            Self::Gt => lhs > rhs,
        }
    }
}

/// Declarative data binding rule attached to a widget property.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataBinding {
    /// Dotted path inside [`DataStore`] (e.g. `"player.health"`).
    pub path: String,
    /// Optional format specifier for text interpolation (e.g. `".0"`, `".1"`, `"%"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Optional denominator path to compute normalized ratio `path / max_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_path: Option<String>,
}

impl DataBinding {
    /// Bind directly to `path`.
    pub fn path(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            format: None,
            max_path: None,
        }
    }

    /// Bind to a ratio `path / max_path`.
    pub fn ratio(path: impl Into<String>, max_path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            format: None,
            max_path: Some(max_path.into()),
        }
    }

    /// Evaluate normalized `[0, 1]` ratio if `max_path` is set, or clamped raw float otherwise.
    pub fn eval_ratio(&self, store: &DataStore) -> Option<f32> {
        let cur = store.get_f64(&self.path)?;
        let ratio = if let Some(max_p) = &self.max_path {
            let max_v = store.get_f64(max_p)?;
            if max_v.abs() <= 1e-9 {
                0.0
            } else {
                cur / max_v
            }
        } else {
            cur
        };
        if ratio.is_finite() {
            Some((ratio as f32).clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

/// Deterministic flat path -> [`DataValue`] store with dirty-key change tracking.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DataStore {
    values: BTreeMap<String, DataValue>,
    #[serde(skip)]
    version: u64,
    #[serde(skip)]
    dirty_keys: BTreeSet<String>,
}

impl DataStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a key-path value, bumping [`Self::version`] and recording it dirty if changed.
    pub fn set(&mut self, path: impl Into<String>, value: DataValue) -> bool {
        let key = path.into();
        if self.values.get(&key) == Some(&value) {
            return false;
        }
        self.values.insert(key.clone(), value);
        self.version = self.version.wrapping_add(1);
        self.dirty_keys.insert(key);
        true
    }

    /// Convenience setter for `Float`.
    pub fn set_f64(&mut self, path: impl Into<String>, value: f64) -> bool {
        self.set(path, DataValue::Float(value))
    }

    /// Convenience setter for `Int`.
    pub fn set_i64(&mut self, path: impl Into<String>, value: i64) -> bool {
        self.set(path, DataValue::Int(value))
    }

    /// Convenience setter for `Bool`.
    pub fn set_bool(&mut self, path: impl Into<String>, value: bool) -> bool {
        self.set(path, DataValue::Bool(value))
    }

    /// Convenience setter for `Text`.
    pub fn set_text(&mut self, path: impl Into<String>, value: impl Into<String>) -> bool {
        self.set(path, DataValue::Text(value.into()))
    }

    /// Convenience setter for `Vec2`.
    pub fn set_vec2(&mut self, path: impl Into<String>, value: [f32; 2]) -> bool {
        self.set(path, DataValue::Vec2(value))
    }

    /// Convenience setter for `Color`.
    pub fn set_color(&mut self, path: impl Into<String>, value: Color) -> bool {
        self.set(path, DataValue::Color(value))
    }

    /// Remove a key from the store.
    pub fn remove(&mut self, path: &str) -> Option<DataValue> {
        let removed = self.values.remove(path);
        if removed.is_some() {
            self.version = self.version.wrapping_add(1);
            self.dirty_keys.insert(path.to_string());
        }
        removed
    }

    /// Borrow value at `path`.
    #[inline]
    pub fn get(&self, path: &str) -> Option<&DataValue> {
        self.values.get(path)
    }

    /// True if `path` exists in the store.
    #[inline]
    pub fn contains(&self, path: &str) -> bool {
        self.values.contains_key(path)
    }

    /// Read numeric value as `f64`.
    #[inline]
    pub fn get_f64(&self, path: &str) -> Option<f64> {
        self.values.get(path).and_then(DataValue::as_f64)
    }

    /// Read numeric value as `f32`.
    #[inline]
    pub fn get_f32(&self, path: &str) -> Option<f32> {
        self.values.get(path).and_then(DataValue::as_f32)
    }

    /// Read integer value as `i64`.
    #[inline]
    pub fn get_i64(&self, path: &str) -> Option<i64> {
        self.values.get(path).and_then(DataValue::as_i64)
    }

    /// Read boolean value.
    #[inline]
    pub fn get_bool(&self, path: &str) -> Option<bool> {
        self.values.get(path).and_then(DataValue::as_bool)
    }

    /// Read text value.
    #[inline]
    pub fn get_str(&self, path: &str) -> Option<&str> {
        self.values.get(path).and_then(DataValue::as_str)
    }

    /// Read `Vec2` value.
    #[inline]
    pub fn get_vec2(&self, path: &str) -> Option<[f32; 2]> {
        self.values.get(path).and_then(DataValue::as_vec2)
    }

    /// Read `Color` value.
    #[inline]
    pub fn get_color(&self, path: &str) -> Option<Color> {
        self.values.get(path).and_then(DataValue::as_color)
    }

    /// Monotonic mutation counter.
    #[inline]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Keys mutated since the last [`Self::clear_dirty`].
    #[inline]
    pub fn dirty_keys(&self) -> &BTreeSet<String> {
        &self.dirty_keys
    }

    /// Clear dirty tracking after a frame update.
    pub fn clear_dirty(&mut self) {
        self.dirty_keys.clear();
    }

    /// Iterate all `(path, value)` pairs in sorted deterministic key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &DataValue)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Number of entries in the store.
    #[inline]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// True if empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}
