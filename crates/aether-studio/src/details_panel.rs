//! The details panel: every component field of the selection, with its unit and range, from the
//! same table the `set` command validates against. It only describes edits; the app runs them.

use crate::chrome_ui::fit_text;
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{edit_text, PanelId, Rect, UiBuilder};
use crate::ui_renderer::UiDrawList;
use std::collections::BTreeSet;
use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::fields::{self, FieldKind, FieldSpec};
use serde_json::{json, Value};

const ROW: f32 = 26.0;
/// An open dropdown: field rectangle, path, weather flag, options, current value.
type DropdownPopup = (Rect, String, bool, &'static [&'static str], Option<String>);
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
    /// Sections folded shut, by name.
    pub collapsed: BTreeSet<String>,
    /// The property search text, and whether it has the keyboard.
    pub filter: String,
    pub filter_focus: bool,
    /// Row id of the enum whose list is open.
    pub dropdown: Option<String>,
    seeded: bool,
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
        self.editing.is_some() || self.filter_focus
    }

    pub fn cancel(&mut self) {
        self.editing = None;
        self.error = None;
        self.filter_focus = false;
        self.dropdown = None;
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
            if adding { "Close list" } else { "Add component" },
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
        if !self.seeded {
            self.seeded = true;
            self.collapsed.insert("network".to_string());
        }
        if self.shown != primary {
            self.shown = primary;
            self.scroll = 0;
            self.adding = false;
            self.dropdown = None;
            self.cancel();
        }
        let mut command = if read_only {
            None
        } else {
            self.type_into(ui, selection)
        };
        if self.filter_focus {
            edit_text(&mut self.filter, &ui.input);
            if ui.input.enter {
                self.filter_focus = false;
            }
        }

        // Search box.
        let search = Rect::new(content.x, content.y, content.w, 24.0);
        if ui.text_field(
            PanelId::Inspector,
            "details.search",
            search,
            &self.filter,
            "Search properties",
            self.filter_focus,
        ) {
            self.filter_focus = true;
            self.editing = None;
        }
        let top = search.bottom() + space::SM;

        // The rows to show: collapsed sections and non-matching fields dropped.
        let needle = self.filter.trim().to_ascii_lowercase();
        let mut rows: Vec<Row> = Vec::new();
        let mut section = String::new();
        for row in Self::rows(scene, selection, primary, self.adding) {
            if row.kind.is_none() && row.button.is_none() && row.text.starts_with("-- ") {
                section = row.text[3..].to_string();
                rows.push(row);
            } else if let Some((path, _, spec, _)) = &row.kind {
                if needle.is_empty() {
                    if self.collapsed.contains(&section) {
                        continue;
                    }
                } else if !spec.label.to_ascii_lowercase().contains(&needle)
                    && !path.to_ascii_lowercase().contains(&needle)
                {
                    continue;
                }
                rows.push(row);
            } else if needle.is_empty()
                || (row.text.is_empty() && row.button.is_none())
                || (row.kind.is_none() && row.button.is_none())
            {
                rows.push(row);
            }
        }
        if !needle.is_empty() {
            // Drop headings with nothing under them.
            let mut kept: Vec<Row> = Vec::new();
            let mut pending: Option<Row> = None;
            for row in rows {
                if row.kind.is_none() && row.button.is_none() && row.text.starts_with("-- ") {
                    pending = Some(row);
                } else {
                    if row.kind.is_some() {
                        if let Some(h) = pending.take() {
                            kept.push(h);
                        }
                    }
                    kept.push(row);
                }
            }
            rows = kept;
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(1));

        let scale = ui.ui_scale * type_scale::BODY;
        let cap = ui.ui_scale * type_scale::CAPTION;
        let label_w = content.w * 0.42 - space::SM;
        let value_x = content.x + content.w * 0.44;
        let reset_w = 22.0;
        let value_w = (content.right() - value_x - reset_w - 2.0).max(40.0);
        let mut popup: Option<DropdownPopup> = None;
        let mut y = top;
        for row in rows.into_iter().skip(self.scroll) {
            let heading = row.kind.is_none() && row.button.is_none();
            let is_section = heading && row.text.starts_with("-- ");
            let h = if is_section {
                28.0
            } else if heading {
                30.0
            } else {
                ROW
            };
            if y + h > content.bottom() {
                break;
            }
            let ui_scale = ui.ui_scale;
            let ty = |h: f32| y + (h - 14.0 * ui_scale) * 0.5;
            if let Some((id, label, run)) = row.button {
                if id == ADD_MENU {
                    let rect = Rect::new(content.x, y + 1.0, content.w, h - 2.0);
                    if ui.button_styled(
                        PanelId::Inspector,
                        &id,
                        rect,
                        label,
                        self.adding,
                        ButtonKind::Normal,
                        None,
                    ) && !read_only
                    {
                        self.adding = !self.adding;
                    }
                } else if id.starts_with("details.add.") {
                    let rect = Rect::new(content.x + space::LG, y + 1.0, content.w - space::LG, h - 2.0);
                    if ui.button_styled(
                        PanelId::Inspector,
                        &id,
                        rect,
                        label,
                        false,
                        ButtonKind::Ghost,
                        Some(Icon::Layers),
                    ) && !read_only
                    {
                        self.adding = false;
                        command = Some(run);
                    }
                } else if ui.button_styled(
                    PanelId::Inspector,
                    &id,
                    Rect::new(content.right() - 64.0, y + 2.0, 64.0, h - 4.0),
                    label,
                    false,
                    ButtonKind::Ghost,
                    None,
                ) && !read_only
                {
                    self.adding = false;
                    command = Some(run);
                }
            } else if let Some((path, weather, spec, value)) = row.kind {
                let area = Rect::new(value_x, y + 2.0, value_w, h - 4.0);
                ui.draw.push_text(
                    content.x + space::XS,
                    ty(h),
                    scale,
                    color::TEXT,
                    &fit_text(spec.label, scale, label_w),
                );
                let open = self.editing.as_ref().filter(|e| e.id == row.id);
                let mut edit = FieldEdit {
                    id: row.id.clone(),
                    path: path.clone(),
                    weather,
                    kind: spec.kind,
                    buffer: row.value.clone(),
                    fresh: true,
                };
                match spec.kind {
                    FieldKind::ReadOnly => {
                        ui.draw.push_text(
                            value_x + space::SM,
                            ty(h),
                            scale,
                            color::TEXT_MUTED,
                            &fit_text(&row.value, scale, value_w - space::SM),
                        );
                        ui.hit(PanelId::Inspector, &row.id, area);
                    }
                    FieldKind::Bool => {
                        let on = value.as_bool().unwrap_or(false);
                        let boxr = Rect::new(value_x, y + (h - 18.0) * 0.5, 18.0, 18.0);
                        let (hover, clicked) = ui.hit(PanelId::Inspector, &row.id, boxr);
                        let fill = if on { color::ACCENT } else { color::SURFACE_0 };
                        let line = if on {
                            color::ACCENT
                        } else if hover {
                            color::TEXT_MUTED
                        } else {
                            color::SEPARATOR
                        };
                        ui.draw
                            .push_rect([boxr.x, boxr.y, boxr.w, boxr.h], fill, line, 1.0, radius::SM);
                        if on {
                            draw_icon(
                                &mut ui.draw,
                                [boxr.x + 1.0, boxr.y + 1.0, 16.0, 16.0],
                                [1.0; 4],
                                Icon::Check,
                            );
                        }
                        ui.draw.push_text(
                            boxr.right() + space::SM,
                            ty(h),
                            cap,
                            color::TEXT_MUTED,
                            if on { "on" } else { "off" },
                        );
                        if clicked && !read_only {
                            self.error = None;
                            self.editing = None;
                            command = Some(Self::set_command(&edit, selection, json!(!on)));
                        }
                    }
                    FieldKind::Enum(options) => {
                        let is_open = self.dropdown.as_deref() == Some(row.id.as_str());
                        let (hover, clicked) = ui.hit(PanelId::Inspector, &row.id, area);
                        let line = if is_open {
                            color::ACCENT
                        } else if hover {
                            color::TEXT_MUTED
                        } else {
                            color::SEPARATOR
                        };
                        ui.draw.push_rect(
                            [area.x, area.y, area.w, area.h],
                            color::SURFACE_2,
                            line,
                            1.0,
                            radius::SM,
                        );
                        ui.draw.push_text(
                            area.x + space::SM,
                            ty(h),
                            scale,
                            color::TEXT,
                            &fit_text(&row.value, scale, area.w - 2.0 * space::LG - space::SM),
                        );
                        draw_icon(
                            &mut ui.draw,
                            [area.right() - 18.0, area.y + (area.h - 14.0) * 0.5, 14.0, 14.0],
                            color::TEXT_MUTED,
                            Icon::ChevronDown,
                        );
                        if clicked && !read_only {
                            self.editing = None;
                            self.error = None;
                            self.dropdown = if is_open { None } else { Some(row.id.clone()) };
                        }
                        if is_open {
                            popup = Some((area, path.clone(), weather, options, value.as_str().map(str::to_string)));
                        }
                    }
                    _ => {
                        let (hover, clicked) = ui.hit(PanelId::Inspector, &row.id, area);
                        let active = open.is_some();
                        let line = if active {
                            color::ACCENT
                        } else if hover {
                            color::TEXT_MUTED
                        } else {
                            color::SEPARATOR
                        };
                        ui.draw.push_rect(
                            [area.x, area.y, area.w, area.h],
                            color::SURFACE_0,
                            line,
                            1.0,
                            radius::SM,
                        );
                        let mut tx = area.x + space::SM;
                        let is_colour = matches!(spec.kind, FieldKind::Vector { len: 3 | 4, .. })
                            && (path.contains("colour")
                                || path.contains("color")
                                || spec.label.to_ascii_lowercase().contains("colour"));
                        if is_colour {
                            if let Some(rgb) = value.as_array().filter(|a| a.len() >= 3) {
                                let ch = |i: usize| {
                                    (rgb[i].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32).powf(1.0 / 2.2)
                                };
                                ui.draw.push_rect(
                                    [tx, area.y + 4.0, 18.0, area.h - 8.0],
                                    [ch(0), ch(1), ch(2), 1.0],
                                    color::SEPARATOR,
                                    1.0,
                                    radius::SM,
                                );
                                tx += 18.0 + space::SM;
                            }
                        }
                        let unit = if spec.unit.is_empty() || active {
                            String::new()
                        } else {
                            spec.unit.to_string()
                        };
                        let unit_w = if unit.is_empty() {
                            0.0
                        } else {
                            UiDrawList::measure_text_width(&unit, cap) + space::SM
                        };
                        let room = (area.right() - tx - unit_w - space::SM).max(8.0);
                        let shown = match open {
                            Some(e) => {
                                let mut b = e.buffer.clone();
                                b.push('|');
                                fit_end(&b, scale, room)
                            }
                            None => fit_text(&row.value, scale, room),
                        };
                        ui.draw.push_text(tx, ty(h), scale, color::TEXT, &shown);
                        if !unit.is_empty() {
                            ui.draw.push_text(
                                area.right() - unit_w,
                                ty(h) + 1.0,
                                cap,
                                color::TEXT_MUTED,
                                &unit,
                            );
                        }
                        if clicked && !read_only {
                            self.error = None;
                            self.dropdown = None;
                            self.filter_focus = false;
                            if matches!(spec.kind, FieldKind::Json) {
                                edit.buffer = value.to_string();
                            }
                            self.editing = Some(edit.clone());
                        }
                    }
                }
                // Reset to default, when the value differs from a known default.
                if let Some(default) = default_for(&path) {
                    if !same_value(&default, &value) && !matches!(spec.kind, FieldKind::ReadOnly) {
                        let rect = Rect::new(value_x + value_w + 2.0, y + 3.0, reset_w - 2.0, h - 6.0);
                        let id = format!("details.reset.{path}");
                        if ui.button_styled(
                            PanelId::Inspector,
                            &id,
                            rect,
                            "",
                            false,
                            ButtonKind::Ghost,
                            Some(Icon::Reset),
                        ) && !read_only
                        {
                            self.editing = None;
                            command = Some(Self::set_command(&edit, selection, default));
                        }
                    }
                }
            } else if is_section {
                let name = row.text[3..].to_string();
                let closed = self.collapsed.contains(&name) && needle.is_empty();
                let rect = Rect::new(content.x, y + 2.0, content.w, h - 4.0);
                ui.draw.push_rect(
                    [rect.x, rect.y, rect.w, rect.h],
                    color::SURFACE_2,
                    color::CLEAR,
                    0.0,
                    radius::SM,
                );
                let (_, clicked) = ui.hit(
                    PanelId::Inspector,
                    &format!("details.section.{name}"),
                    Rect::new(rect.x, rect.y, rect.w - 70.0, rect.h),
                );
                draw_icon(
                    &mut ui.draw,
                    [rect.x + space::XS, rect.y + (rect.h - 14.0) * 0.5, 14.0, 14.0],
                    color::TEXT_MUTED,
                    if closed { Icon::ChevronRight } else { Icon::ChevronDown },
                );
                ui.draw.push_text(
                    rect.x + 24.0,
                    ty(h) - 1.0,
                    scale,
                    color::ACCENT_HOVER,
                    &section_title(&name),
                );
                if clicked && !self.collapsed.remove(&name) {
                    self.collapsed.insert(name);
                }
            } else {
                ui.draw.push_text(
                    content.x + space::XS,
                    ty(h),
                    ui.ui_scale * type_scale::TITLE,
                    color::TEXT,
                    &fit_text(&row.text, ui.ui_scale * type_scale::TITLE, content.w - space::SM),
                );
            }
            y += h;
        }

        // The open dropdown list, over the rows (which it hides from the pointer).
        if let Some((field, path, weather, options, current)) = popup {
            let line_h = 24.0;
            let shown = options.len().min(8);
            let ph = shown as f32 * line_h + space::SM;
            let below = field.bottom() + 2.0;
            let py = if below + ph <= content.bottom() { below } else { (field.y - ph - 2.0).max(content.y) };
            let pop = Rect::new(field.x, py, field.w, ph);
            ui.hit_regions.retain(|r| r.rect.intersect(&pop).is_none());
            ui.draw.set_clip(Some(bounds.clip_u32()));
            ui.draw.push_rect(
                [pop.x, pop.y, pop.w, pop.h],
                color::SURFACE_0,
                color::ACCENT,
                1.0,
                radius::SM,
            );
            for (i, option) in options.iter().take(shown).enumerate() {
                let rect = Rect::new(pop.x + 3.0, pop.y + 4.0 + i as f32 * line_h, pop.w - 6.0, line_h - 2.0);
                let id = format!("details.option.{path}.{i}");
                if ui.button_styled(
                    PanelId::Inspector,
                    &id,
                    rect,
                    option,
                    current.as_deref() == Some(*option),
                    ButtonKind::Ghost,
                    None,
                ) && !read_only
                {
                    let edit = FieldEdit {
                        id: String::new(),
                        path: path.clone(),
                        weather,
                        kind: FieldKind::Text,
                        buffer: String::new(),
                        fresh: false,
                    };
                    command = Some(Self::set_command(&edit, selection, json!(option)));
                    self.dropdown = None;
                }
            }
            if ui.input.left_clicked && !pop.contains(ui.input.mouse_x, ui.input.mouse_y) && !field.contains(ui.input.mouse_x, ui.input.mouse_y) {
                self.dropdown = None;
            }
        }
        if let Some(error) = &self.error {
            ui.draw.set_clip(Some(bounds.clip_u32()));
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

/// A heading like "light" as "Light".
fn section_title(name: &str) -> String {
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().replace('_', " "),
        None => String::new(),
    }
}

/// The value a field starts with, where that is fixed for every entity.
pub fn default_for(path: &str) -> Option<Value> {
    Some(match path {
        "transform.translation" => json!([0.0, 0.0, 0.0]),
        "transform.scale" => json!([1.0, 1.0, 1.0]),
        "visible" => json!(true),
        "mesh.lod_bias" => json!(0.0),
        "mesh.cast_shadows" | "mesh.receive_shadows" | "light.cast_shadows" => json!(true),
        "light.intensity" => json!(10.0),
        "light.inner_cone_deg" => json!(25.0),
        "light.outer_cone_deg" => json!(45.0),
        _ => return None,
    })
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(0.0) - y.as_f64().unwrap_or(0.0)).abs() < 1e-4
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_value(p, q))
        }
        _ => a == b,
    }
}

/// The end of `text` that fits in `width` (so a caret at the end stays visible).
fn fit_end(text: &str, scale: f32, width: f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    for start in 0..chars.len() {
        let s: String = chars[start..].iter().collect();
        if UiDrawList::measure_text_width(&s, scale) <= width {
            return s;
        }
    }
    String::new()
}
