//! The details panel: every component field of the selection, with its unit and range, from the
//! same table the `set` command validates against. It only describes edits; the app runs them.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::fields::{self, FieldKind, FieldSpec};
use serde_json::{json, Value};

const ROW: f32 = 18.0;
const ADD_MENU: &str = "details.add_menu";

/// An editor command the panel wants run.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelCommand {
    pub name: &'static str,
    pub args: Value,
}

#[derive(Clone, Debug)]
pub struct FieldEdit {
    /// Hit-region id of the row being typed into.
    pub id: String,
    pub path: String,
    pub weather: bool,
    pub kind: FieldKind,
    pub buffer: String,
    /// The next typed character replaces the whole value.
    pub fresh: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DetailsPanel {
    pub editing: Option<FieldEdit>,
    pub scroll: usize,
    pub error: Option<String>,
    /// The list of components that can be added is open.
    pub adding: bool,
    shown: Option<EntityId>,
}

/// The value as text a person can type back.
pub fn format_value(value: &Value) -> String {
    fn number(n: f64) -> String {
        let s = format!("{n:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".into()
        } else {
            s.into()
        }
    }
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => number(n.as_f64().unwrap_or(0.0)),
        Value::Array(a) if a.iter().all(Value::is_number) => a
            .iter()
            .map(|v| number(v.as_f64().unwrap_or(0.0)))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Array(a) if a.iter().all(Value::is_string) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

/// Typed text back into a value. Range checks happen in the command.
pub fn parse_value(kind: FieldKind, text: &str) -> Result<Value, String> {
    let text = text.trim();
    let number = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("'{}' is not a number", s.trim()))
    };
    let vector = |len: usize| -> Result<Value, String> {
        let parts: Vec<&str> = text
            .trim_matches(['[', ']'])
            .split([',', ' '])
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() != len {
            return Err(format!("expected {len} numbers"));
        }
        Ok(Value::Array(
            parts
                .into_iter()
                .map(|p| number(p).map(|v| json!(v)))
                .collect::<Result<_, _>>()?,
        ))
    };
    Ok(match kind {
        FieldKind::Float { .. } => json!(number(text)?),
        FieldKind::Int { .. } => json!(text
            .parse::<i64>()
            .map_err(|_| format!("'{text}' is not a whole number"))?),
        FieldKind::Bool => json!(text
            .parse::<bool>()
            .map_err(|_| "expected true or false".to_string())?),
        FieldKind::Text | FieldKind::Enum(_) => json!(text),
        FieldKind::OptionalText if text.is_empty() => Value::Null,
        FieldKind::OptionalText => json!(text),
        FieldKind::Vector { len, .. } => vector(len)?,
        FieldKind::OptionalVector { .. } if text.is_empty() => Value::Null,
        FieldKind::OptionalVector { len, .. } => vector(len)?,
        FieldKind::StringList => json!(text
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()),
        FieldKind::Json => serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?,
        FieldKind::ReadOnly => return Err("read only".into()),
    })
}

struct Row {
    id: String,
    text: String,
    value: String,
    kind: Option<(String, bool, &'static FieldSpec, Value)>,
    button: Option<(String, &'static str, PanelCommand)>,
}

impl DetailsPanel {
    pub fn is_typing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn cancel(&mut self) {
        self.editing = None;
        self.error = None;
    }

    /// Scroll by wheel notches; positive wheel moves towards the top.
    pub fn wheel(&mut self, delta: f32) {
        let step = (delta.abs() * 3.0).ceil() as usize;
        if delta > 0.0 {
            self.scroll = self.scroll.saturating_sub(step);
        } else if delta < 0.0 {
            self.scroll += step;
        }
    }

    fn field_row(weather: bool, path: &str, spec: &'static FieldSpec, value: Value) -> Row {
        let unit = if spec.unit.is_empty() {
            String::new()
        } else {
            format!(" [{}]", spec.unit)
        };
        let prefix = if weather {
            "details.weather."
        } else {
            "details.field."
        };
        Row {
            id: format!("{prefix}{path}"),
            text: format!("{}{unit}", spec.label),
            value: format_value(&value),
            kind: Some((path.to_string(), weather, spec, value)),
            button: None,
        }
    }

    fn rows(
        scene: &UnifiedScene,
        selection: &[EntityId],
        primary: Option<EntityId>,
        adding: bool,
    ) -> Vec<Row> {
        let heading = |text: String| Row {
            id: String::new(),
            text,
            value: String::new(),
            kind: None,
            button: None,
        };
        let Some(entity) = primary.and_then(|id| scene.get(id)) else {
            let weather = serde_json::to_value(&scene.weather).unwrap_or_default();
            let mut rows = vec![heading("Nothing selected - world weather".into())];
            for spec in fields::WEATHER_FIELDS {
                rows.push(Self::field_row(
                    true,
                    spec.path,
                    spec,
                    weather[spec.path].clone(),
                ));
            }
            return rows;
        };
        let title = if selection.len() > 1 {
            format!("{} (+{} more)", entity.name, selection.len() - 1)
        } else {
            format!("{}  #{}", entity.name, entity.id.0)
        };
        let mut rows = vec![heading(title)];
        let mut menu = heading(String::new());
        menu.button = Some((
            ADD_MENU.to_string(),
            if adding { "- close" } else { "+ add" },
            PanelCommand {
                name: "",
                args: Value::Null,
            },
        ));
        menu.text = "add".into();
        rows.push(menu);
        if adding {
            for name in fields::COMPONENTS {
                if !fields::has_component(entity, name) {
                    let mut row = heading(String::new());
                    row.button = Some((
                        format!("details.add.{name}"),
                        name,
                        PanelCommand {
                            name: "add_component",
                            args: json!({"ids": selection, "component": name}),
                        },
                    ));
                    row.text = "add".into();
                    rows.push(row);
                }
            }
        }
        let mut section = String::new();
        for (path, spec, value) in fields::describe(scene, entity.id) {
            let component = path.split('.').next().unwrap_or("").to_string();
            let component = if path.contains('.') {
                component
            } else {
                "actor".to_string()
            };
            if component != section {
                section = component.clone();
                let mut row = heading(format!("-- {component}"));
                if let Some(name) = fields::COMPONENTS.iter().find(|c| **c == component) {
                    row.button = Some((
                        format!("details.remove.{name}"),
                        "remove",
                        PanelCommand {
                            name: "remove_component",
                            args: json!({"ids": selection, "component": name}),
                        },
                    ));
                }
                rows.push(row);
            }
            rows.push(Self::field_row(false, &path, spec, value));
        }
        rows
    }

    fn set_command(edit: &FieldEdit, selection: &[EntityId], value: Value) -> PanelCommand {
        if edit.weather {
            PanelCommand {
                name: "weather_set",
                args: json!({"field": edit.path, "value": value}),
            }
        } else {
            PanelCommand {
                name: "set",
                args: json!({"ids": selection, "field": edit.path, "value": value}),
            }
        }
    }

    /// Apply this frame's typing to the open field. Returns the command to run on Enter.
    fn type_into(&mut self, ui: &UiBuilder, selection: &[EntityId]) -> Option<PanelCommand> {
        let edit = self.editing.as_mut()?;
        for &c in &ui.input.typed_chars {
            if c.is_control() {
                continue;
            }
            if edit.fresh {
                edit.buffer.clear();
                edit.fresh = false;
            }
            edit.buffer.push(c);
        }
        if ui.input.backspace {
            edit.fresh = false;
            edit.buffer.pop();
        }
        if !ui.input.enter {
            return None;
        }
        match parse_value(edit.kind, &edit.buffer) {
            Ok(value) => {
                let command = Self::set_command(edit, selection, value);
                self.editing = None;
                self.error = None;
                Some(command)
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    pub fn render(
        &mut self,
        ui: &mut UiBuilder,
        scene: &UnifiedScene,
        selection: &[EntityId],
        primary: Option<EntityId>,
        bounds: Rect,
        read_only: bool,
    ) -> Option<PanelCommand> {
        let content = ui.panel_frame(PanelId::Inspector, bounds, Some("Details"));
        if !content.is_non_empty() {
            return None;
        }
        if self.shown != primary {
            self.shown = primary;
            self.scroll = 0;
            self.adding = false;
            self.cancel();
        }
        let mut command = if read_only {
            None
        } else {
            self.type_into(ui, selection)
        };

        let rows = Self::rows(scene, selection, primary, self.adding);
        let visible = ((content.h - ROW) / ROW).floor().max(1.0) as usize;
        self.scroll = self.scroll.min(rows.len().saturating_sub(visible));
        let value_x = content.x + content.w * 0.52;
        let value_w = (content.right() - value_x - 2.0).max(20.0);
        let mut y = content.y;
        for row in rows.into_iter().skip(self.scroll).take(visible) {
            if let Some((id, label, run)) = row.button {
                let area = if row.text == "add" {
                    ui.label(content.x + 4.0, y + 2.0, ui.palette.text_muted, "add");
                    Rect::new(value_x, y, value_w, ROW - 2.0)
                } else {
                    ui.label(content.x + 4.0, y + 2.0, ui.palette.accent_cyan, &row.text);
                    Rect::new(content.right() - 60.0, y, 58.0, ROW - 2.0)
                };
                if ui.button(PanelId::Inspector, &id, area, label, false) && !read_only {
                    if id == ADD_MENU {
                        self.adding = !self.adding;
                    } else {
                        self.adding = false;
                        command = Some(run);
                    }
                }
            } else if let Some((path, weather, spec, value)) = row.kind {
                ui.label(content.x + 4.0, y + 2.0, ui.palette.text_primary, &row.text);
                let open = self.editing.as_ref().filter(|e| e.id == row.id);
                let shown = match open {
                    Some(e) => format!("{}_", e.buffer),
                    None => clip(&row.value, value_w),
                };
                let area = Rect::new(value_x, y, value_w, ROW - 2.0);
                let active = open.is_some();
                if ui.button(PanelId::Inspector, &row.id, area, &shown, active) && !read_only {
                    let mut edit = FieldEdit {
                        id: row.id.clone(),
                        path,
                        weather,
                        kind: spec.kind,
                        buffer: row.value.clone(),
                        fresh: true,
                    };
                    self.error = None;
                    match spec.kind {
                        FieldKind::ReadOnly => {}
                        FieldKind::Bool => {
                            let flipped = json!(!value.as_bool().unwrap_or(false));
                            self.editing = None;
                            command = Some(Self::set_command(&edit, selection, flipped));
                        }
                        FieldKind::Enum(options) => {
                            let at = options
                                .iter()
                                .position(|o| Some(*o) == value.as_str())
                                .map_or(0, |i| (i + 1) % options.len());
                            self.editing = None;
                            command = Some(Self::set_command(&edit, selection, json!(options[at])));
                        }
                        _ => {
                            if matches!(spec.kind, FieldKind::Json) {
                                edit.buffer = value.to_string();
                            }
                            self.editing = Some(edit);
                        }
                    }
                }
            } else {
                ui.label(content.x + 4.0, y + 2.0, ui.palette.accent_cyan, &row.text);
            }
            y += ROW;
        }
        if let Some(error) = &self.error {
            ui.label(
                content.x + 4.0,
                content.bottom() - 14.0,
                ui.palette.accent_amber,
                error,
            );
        }
        command
    }
}

fn clip(text: &str, width: f32) -> String {
    let max = (width / 7.0).max(4.0) as usize;
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let head: String = text.chars().take(max.saturating_sub(2)).collect();
        format!("{head}..")
    }
}
