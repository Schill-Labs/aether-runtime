//! The details panel: every component field of the selection, with its unit and range, from the
//! same table the `set` command validates against. It only describes edits; the app runs them.

use crate::chrome_ui::fit_text;
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{edit_text, PanelId, Rect, UiBuilder};
use crate::ui_renderer::UiDrawList;
use std::collections::{BTreeMap, BTreeSet};
use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::fields::{self, FieldKind, FieldSpec};
use serde_json::{json, Value};

const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_HOME: u32 = 0x24;
const VK_END: u32 = 0x23;
const VK_DELETE: u32 = 0x2E;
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
    /// Where typing goes, in characters from the start.
    pub caret: usize,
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
    /// A number being dragged by its label: previewed, then set once on release.
    scrub: Option<Scrub>,
    /// Row id of the colour whose picker is open, and the colour being dragged.
    picker: Option<String>,
    color_draft: Option<(String, Vec<f64>)>,
    color_drag: Option<usize>,
    /// Row id of the asset field whose list is open.
    asset_list: Option<String>,
    /// Project assets (id, name) the asset pickers offer.
    pub assets: Vec<(String, String)>,
    /// Properties copied with Copy: field path and value.
    pub clipboard: Vec<(String, Value)>,
    /// The component section the user last worked in (what Copy copies).
    pub last_section: Option<String>,
    seeded: bool,
    shown: Option<EntityId>,
}

/// A number being dragged by its label.
#[derive(Clone, Debug)]
struct Scrub {
    path: String,
    weather: bool,
    kind: FieldKind,
    start_x: f32,
    start: f64,
    value: f64,
}

/// `n` of a jiggle field path such as `jiggle.chain.3.name` when it ends in `suffix`.
fn jiggle_row_index(path: &str, suffix: &str, prefix: &str) -> Option<usize> {
    path.strip_prefix(prefix)?.strip_suffix(suffix)?.parse().ok()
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
    /// The selected objects disagree about this field.
    mixed: bool,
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
            mixed: false,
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
            mixed: false,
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
        // Fields on which the other selected objects differ from the primary one.
        let mut mixed: BTreeSet<String> = BTreeSet::new();
        let own: BTreeMap<String, Value> = fields::describe(scene, entity.id)
            .into_iter()
            .map(|(p, _, v)| (p, v))
            .collect();
        for &other in selection.iter().filter(|id| **id != entity.id) {
            if scene.get(other).is_none() {
                continue;
            }
            let theirs: BTreeMap<String, Value> = fields::describe(scene, other)
                .into_iter()
                .map(|(p, _, v)| (p, v))
                .collect();
            for (path, value) in &own {
                if theirs.get(path).is_none_or(|v| !same_value(v, value)) {
                    mixed.insert(path.clone());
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
            if let Some(n) = jiggle_row_index(&path, ".name", "jiggle.chain.") {
                let mut row = heading(format!("chain {n}"));
                row.button = Some((
                    format!("details.jiggle.remove_chain.{n}"),
                    "remove chain",
                    PanelCommand {
                        name: "jiggle_remove_chain",
                        args: json!({"ids": selection, "chain": n}),
                    },
                ));
                rows.push(row);
            }
            if let Some(n) = jiggle_row_index(&path, ".bone", "jiggle.collider.") {
                let mut row = heading(format!("collider {n}"));
                row.button = Some((
                    format!("details.jiggle.remove_collider.{n}"),
                    "remove collider",
                    PanelCommand {
                        name: "jiggle_remove_collider",
                        args: json!({"ids": selection, "collider": n}),
                    },
                ));
                rows.push(row);
            }
            if path == "jiggle.document" {
                continue;
            }
            let mut row = Self::field_row(false, &path, spec, value);
            row.mixed = mixed.contains(&path);
            rows.push(row);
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
        let mut chars: Vec<char> = edit.buffer.chars().collect();
        edit.caret = edit.caret.min(chars.len());
        for &c in &ui.input.typed_chars {
            if c.is_control() {
                continue;
            }
            if edit.fresh {
                chars.clear();
                edit.caret = 0;
                edit.fresh = false;
            }
            chars.insert(edit.caret, c);
            edit.caret += 1;
        }
        if ui.input.backspace {
            if edit.fresh {
                chars.clear();
                edit.caret = 0;
            } else if edit.caret > 0 {
                edit.caret -= 1;
                chars.remove(edit.caret);
            }
            edit.fresh = false;
        }
        for &vk in &ui.input.just_pressed_keys {
            match vk {
                VK_LEFT => {
                    edit.caret = edit.caret.saturating_sub(1);
                    edit.fresh = false;
                }
                VK_RIGHT => {
                    edit.caret = (edit.caret + 1).min(chars.len());
                    edit.fresh = false;
                }
                VK_HOME => {
                    edit.caret = 0;
                    edit.fresh = false;
                }
                VK_END => {
                    edit.caret = chars.len();
                    edit.fresh = false;
                }
                VK_DELETE if edit.caret < chars.len() => {
                    chars.remove(edit.caret);
                    edit.fresh = false;
                }
                _ => {}
            }
        }
        edit.buffer = chars.into_iter().collect();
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

    /// Copy the fields of the section last worked in (or all of them) from the primary object.
    pub fn copy_properties(&mut self, scene: &UnifiedScene, primary: Option<EntityId>) -> usize {
        let Some(id) = primary.filter(|id| scene.get(*id).is_some()) else {
            return 0;
        };
        let section = self.last_section.clone();
        self.clipboard = fields::describe(scene, id)
            .into_iter()
            .filter(|(path, spec, _)| {
                !matches!(spec.kind, FieldKind::ReadOnly)
                    && !matches!(path.as_str(), "name" | "id" | "parent")
                    && match section.as_deref() {
                        Some(sec) => section_of(path) == sec,
                        // With no section chosen, where the object stands is not copied.
                        None => section_of(path) != "transform",
                    }
            })
            .map(|(path, _, value)| (path, value))
            .collect();
        self.clipboard.len()
    }

    /// The command that writes the copied values onto the selection, as one undo step. Only
    /// fields the target has (it must own the component) are written.
    pub fn paste_command(&self, scene: &UnifiedScene, selection: &[EntityId]) -> Option<PanelCommand> {
        if self.clipboard.is_empty() {
            return None;
        }
        let mut commands = Vec::new();
        for &id in selection {
            let Some(entity) = scene.get(id) else { continue };
            let has: BTreeSet<String> = fields::describe(scene, entity.id)
                .into_iter()
                .map(|(p, _, _)| p)
                .collect();
            for (path, value) in &self.clipboard {
                if has.contains(path) {
                    commands.push(json!({"name": "set", "args": {"ids": [id], "field": path, "value": value}}));
                }
            }
        }
        (!commands.is_empty()).then(|| PanelCommand {
            name: "batch",
            args: json!({"commands": commands, "label": "Paste properties"}),
        })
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
        // A dragged number is previewed and set once, when the button comes up.
        if self.scrub.is_some() && !read_only {
            if ui.input.left_down {
                if let Some(sc) = &mut self.scrub {
                    let speed = if ui.input.shift { 0.1 } else if ui.input.ctrl { 10.0 } else { 1.0 };
                    let raw = sc.start + f64::from(ui.input.mouse_x - sc.start_x) * scrub_step(sc.kind, sc.start) * speed;
                    sc.value = clamp_scrub(sc.kind, raw);
                }
            } else if let Some(sc) = self.scrub.take() {
                if (sc.value - sc.start).abs() > 1e-9 {
                    let value = match sc.kind {
                        FieldKind::Int { .. } => json!(sc.value.round() as i64),
                        _ => json!((sc.value * 10_000.0).round() / 10_000.0),
                    };
                    let edit = FieldEdit {
                        id: String::new(),
                        path: sc.path,
                        weather: sc.weather,
                        kind: sc.kind,
                        buffer: String::new(),
                        fresh: false,
                        caret: 0,
                    };
                    command = Some(Self::set_command(&edit, selection, value));
                }
            }
        } else if self.scrub.is_some() {
            self.scrub = None;
        }
        // A dragged colour channel is previewed the same way.
        if self.color_drag.is_some() && !ui.input.left_down {
            self.color_drag = None;
            if let (Some((path, values)), false) = (self.color_draft.take(), read_only) {
                let edit = FieldEdit {
                    id: String::new(),
                    path,
                    weather: false,
                    kind: FieldKind::Text,
                    buffer: String::new(),
                    fresh: false,
                    caret: 0,
                };
                let rounded: Vec<f64> = values.iter().map(|v| (v * 1000.0).round() / 1000.0).collect();
                command = Some(Self::set_command(&edit, selection, json!(rounded)));
            }
        }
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
        for row in &mut rows {
            if let Some((path, _, _, value)) = &mut row.kind {
                if let Some(sc) = self.scrub.as_ref().filter(|sc| sc.path == *path) {
                    *value = json!(sc.value);
                    row.value = format_value(value);
                }
                if let Some((_, values)) = self.color_draft.as_ref().filter(|(dp, _)| dp == path) {
                    *value = json!(values);
                    row.value = format_value(value);
                }
            }
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(1));

        let scale = ui.ui_scale * type_scale::BODY;
        let cap = ui.ui_scale * type_scale::CAPTION;
        let label_w = content.w * 0.42 - space::SM;
        let value_x = content.x + content.w * 0.44;
        let reset_w = 22.0;
        let value_w = (content.right() - value_x - reset_w - 2.0).max(40.0);
        let mut popup: Option<DropdownPopup> = None;
        let mut colour_popup: Option<(Rect, String, Vec<f64>)> = None;
        let mut asset_popup: Option<(Rect, String, bool)> = None;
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
                    let rect = Rect::new(content.x, y + 1.0, content.w - 124.0, h - 2.0);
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
                    let copy_r = Rect::new(content.right() - 120.0, y + 1.0, 58.0, h - 2.0);
                    if ui.button_styled(
                        PanelId::Inspector,
                        "details.copy",
                        copy_r,
                        "Copy",
                        !self.clipboard.is_empty(),
                        ButtonKind::Ghost,
                        None,
                    ) {
                        self.copy_properties(scene, primary);
                    }
                    let paste_r = Rect::new(content.right() - 60.0, y + 1.0, 60.0, h - 2.0);
                    if ui.button_styled(
                        PanelId::Inspector,
                        "details.paste",
                        paste_r,
                        "Paste",
                        false,
                        ButtonKind::Ghost,
                        None,
                    ) && !read_only
                    {
                        command = self.paste_command(scene, selection);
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
                if matches!(spec.kind, FieldKind::Float { .. } | FieldKind::Int { .. }) && !read_only {
                    // Dragging the label scrubs the number.
                    let lr = Rect::new(content.x, y + 1.0, label_w + space::XS, h - 2.0);
                    let (hover, pressed) =
                        ui.hit(PanelId::Inspector, &format!("details.scrub.{path}"), lr);
                    if pressed {
                        if let Some(v) = value.as_f64() {
                            self.scrub = Some(Scrub {
                                path: path.clone(),
                                weather,
                                kind: spec.kind,
                                start_x: ui.input.mouse_x,
                                start: v,
                                value: v,
                            });
                            self.editing = None;
                            self.last_section = Some(section_of(&path));
                        }
                    }
                    if hover || self.scrub.as_ref().is_some_and(|sc| sc.path == path) {
                        let w = UiDrawList::measure_text_width(&fit_text(spec.label, scale, label_w), scale);
                        ui.draw.push_rect(
                            [content.x + space::XS, y + h - 5.0, w, 1.0],
                            color::ACCENT,
                            color::CLEAR,
                            0.0,
                            0.0,
                        );
                    }
                }
                let open = self.editing.clone().filter(|e| e.id == row.id);
                let mut edit = FieldEdit {
                    id: row.id.clone(),
                    path: path.clone(),
                    weather,
                    kind: spec.kind,
                    buffer: row.value.clone(),
                    fresh: true,
                    caret: row.value.chars().count(),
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
                        if row.mixed {
                            ui.draw.push_rect(
                                [boxr.x + 4.0, boxr.y + 8.0, 10.0, 2.0],
                                color::TEXT_MUTED,
                                color::CLEAR,
                                0.0,
                                1.0,
                            );
                        } else if on {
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
                            if row.mixed {
                                "mixed"
                            } else if on {
                                "on"
                            } else {
                                "off"
                            },
                        );
                        if clicked && !read_only {
                            self.error = None;
                            self.editing = None;
                            self.last_section = Some(section_of(&path));
                            command = Some(Self::set_command(&edit, selection, json!(row.mixed || !on)));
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
                        let active = open.is_some();
                        let is_colour = matches!(spec.kind, FieldKind::Vector { len: 3 | 4, .. })
                            && (path.contains("colour")
                                || path.contains("color")
                                || spec.label.to_ascii_lowercase().contains("colour"));
                        let is_asset = is_asset_field(&path);
                        // The swatch and the asset button are controls of their own, so the text
                        // box gives up the room they take.
                        let left_pad = if is_colour { 26.0 } else { 0.0 };
                        let right_pad = if is_asset { 24.0 } else { 0.0 };
                        let text_area = Rect::new(
                            area.x + left_pad,
                            area.y,
                            (area.w - left_pad - right_pad).max(20.0),
                            area.h,
                        );
                        let (hover, clicked) = ui.hit(PanelId::Inspector, &row.id, text_area);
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
                        let tx = text_area.x + space::SM;
                        if is_colour {
                            if let Some(rgb) = value.as_array().filter(|a| a.len() >= 3) {
                                let ch = |i: usize| {
                                    (rgb[i].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32).powf(1.0 / 2.2)
                                };
                                let sw = Rect::new(area.x + 3.0, area.y + 3.0, 20.0, area.h - 6.0);
                                let (sw_hover, sw_clicked) =
                                    ui.hit(PanelId::Inspector, &format!("details.swatch.{path}"), sw);
                                ui.draw.push_rect(
                                    [sw.x, sw.y, sw.w, sw.h],
                                    [ch(0), ch(1), ch(2), 1.0],
                                    if sw_hover || self.picker.as_deref() == Some(row.id.as_str()) {
                                        color::TEXT
                                    } else {
                                        color::SEPARATOR
                                    },
                                    1.0,
                                    radius::SM,
                                );
                                if sw_clicked && !read_only {
                                    self.picker = if self.picker.as_deref() == Some(row.id.as_str()) {
                                        None
                                    } else {
                                        Some(row.id.clone())
                                    };
                                    self.editing = None;
                                    self.dropdown = None;
                                    self.asset_list = None;
                                    self.last_section = Some(section_of(&path));
                                }
                                if self.picker.as_deref() == Some(row.id.as_str()) {
                                    colour_popup = Some((area, path.clone(), rgb.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()));
                                }
                            }
                        }
                        if is_asset {
                            let br = Rect::new(area.right() - 24.0, area.y + 2.0, 22.0, area.h - 4.0);
                            if ui.button_styled(
                                PanelId::Inspector,
                                &format!("details.pick.{path}"),
                                br,
                                "",
                                self.asset_list.as_deref() == Some(row.id.as_str()),
                                ButtonKind::Ghost,
                                Some(Icon::Search),
                            ) && !read_only
                            {
                                self.asset_list = if self.asset_list.as_deref() == Some(row.id.as_str()) {
                                    None
                                } else {
                                    Some(row.id.clone())
                                };
                                self.editing = None;
                                self.picker = None;
                                self.dropdown = None;
                            }
                            if self.asset_list.as_deref() == Some(row.id.as_str()) {
                                asset_popup = Some((area, path.clone(), weather));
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
                        let room = (text_area.right() - tx - unit_w - space::SM).max(8.0);
                        let (shown, shown_colour) = match &open {
                            Some(e) => {
                                let mut chars: Vec<char> = e.buffer.chars().collect();
                                chars.insert(e.caret.min(chars.len()), '|');
                                let b: String = chars.into_iter().collect();
                                (fit_end(&b, scale, room), color::TEXT)
                            }
                            None if row.mixed => ("(mixed)".to_string(), color::TEXT_MUTED),
                            None => (fit_text(&row.value, scale, room), color::TEXT),
                        };
                        ui.draw.push_text(tx, ty(h), scale, shown_colour, &shown);
                        if !unit.is_empty() {
                            ui.draw.push_text(
                                text_area.right() - unit_w,
                                ty(h) + 1.0,
                                cap,
                                color::TEXT_MUTED,
                                &unit,
                            );
                        }
                        if clicked && !read_only {
                            self.error = None;
                            self.dropdown = None;
                            self.picker = None;
                            self.asset_list = None;
                            self.filter_focus = false;
                            self.last_section = Some(section_of(&path));
                            if matches!(spec.kind, FieldKind::Json) {
                                edit.buffer = value.to_string();
                                edit.caret = edit.buffer.chars().count();
                            }
                            if let Some(e) = &open {
                                // A click inside an open field puts the caret there.
                                edit.buffer = e.buffer.clone();
                                let chars: Vec<char> = edit.buffer.chars().collect();
                                let rel = ui.input.mouse_x - tx;
                                let mut caret = 0;
                                for i in 1..=chars.len() {
                                    let part: String = chars[..i].iter().collect();
                                    if UiDrawList::measure_text_width(&part, scale) <= rel + 2.0 {
                                        caret = i;
                                    }
                                }
                                edit.caret = caret;
                                edit.fresh = false;
                            }
                            self.editing = Some(edit.clone());
                        }
                    }
                }
                // Reset to default, when the value differs from a known default.
                if let Some(default) = default_for(&path, weather) {
                    if (row.mixed || !same_value(&default, &value))
                        && !matches!(spec.kind, FieldKind::ReadOnly)
                    {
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
                        caret: 0,
                    };
                    command = Some(Self::set_command(&edit, selection, json!(option)));
                    self.dropdown = None;
                }
            }
            if ui.input.left_clicked && !pop.contains(ui.input.mouse_x, ui.input.mouse_y) && !field.contains(ui.input.mouse_x, ui.input.mouse_y) {
                self.dropdown = None;
            }
        }
        // The colour picker: one slider per channel, previewed while dragging, set on release.
        if let Some((field, path, values)) = colour_popup {
            let names = ["R", "G", "B", "A"];
            let n = values.len().min(4);
            let line_h = 26.0;
            let ph = n as f32 * line_h + 34.0;
            let below = field.bottom() + 2.0;
            let py = if below + ph <= content.bottom() { below } else { (field.y - ph - 2.0).max(content.y) };
            let pop = Rect::new(content.x, py, content.w, ph);
            ui.hit_regions.retain(|r| r.rect.intersect(&pop).is_none());
            ui.draw.set_clip(Some(bounds.clip_u32()));
            ui.draw.push_rect([pop.x, pop.y, pop.w, pop.h], color::SURFACE_0, color::ACCENT, 1.0, radius::SM);
            let current = match &self.color_draft {
                Some((dp, v)) if *dp == path => v.clone(),
                _ => values.clone(),
            };
            let hex = |i: usize| (current.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u32;
            ui.draw.push_text(
                pop.x + 8.0,
                pop.y + 8.0,
                cap,
                color::TEXT_MUTED,
                &format!("#{:02X}{:02X}{:02X}", hex(0), hex(1), hex(2)),
            );
            let big = [
                (current[0].clamp(0.0, 1.0) as f32).powf(1.0 / 2.2),
                (current[1].clamp(0.0, 1.0) as f32).powf(1.0 / 2.2),
                (current[2].clamp(0.0, 1.0) as f32).powf(1.0 / 2.2),
                1.0,
            ];
            ui.draw.push_rect([pop.right() - 54.0, pop.y + 6.0, 46.0, 18.0], big, color::SEPARATOR, 1.0, radius::SM);
            for (i, name) in names.iter().enumerate().take(n) {
                let ry = pop.y + 30.0 + i as f32 * line_h;
                ui.draw.push_text(pop.x + 8.0, ry + 5.0, cap, color::TEXT_MUTED, name);
                let track = Rect::new(pop.x + 28.0, ry + 8.0, pop.w - 28.0 - 56.0, 8.0);
                let hit = Rect::new(track.x - 4.0, ry, track.w + 8.0, line_h);
                let (_, pressed) = ui.hit(PanelId::Inspector, &format!("details.color.{path}.{i}"), hit);
                if pressed && !read_only {
                    self.color_drag = Some(i);
                    self.color_draft = Some((path.clone(), values.clone()));
                }
                if self.color_drag == Some(i) && ui.input.left_down {
                    let f = f64::from(((ui.input.mouse_x - track.x) / track.w).clamp(0.0, 1.0));
                    if let Some((_, v)) = self.color_draft.as_mut() {
                        v[i] = f;
                    }
                }
                let v = self
                    .color_draft
                    .as_ref()
                    .filter(|(dp, _)| *dp == path)
                    .map_or(values[i], |(_, v)| v[i]);
                let f = v.clamp(0.0, 1.0) as f32;
                ui.draw.push_rect([track.x, track.y, track.w, track.h], color::SURFACE_2, color::CLEAR, 0.0, 4.0);
                ui.draw.push_rect([track.x, track.y, track.w * f, track.h], color::ACCENT, color::CLEAR, 0.0, 4.0);
                ui.draw.push_rect([track.x + track.w * f - 5.0, track.y - 3.0, 10.0, 14.0], color::TEXT, color::CLEAR, 0.0, 5.0);
                ui.draw.push_text(track.right() + 8.0, ry + 5.0, cap, color::TEXT, &format!("{v:.2}"));
            }
            if ui.input.left_clicked
                && self.color_drag.is_none()
                && !pop.contains(ui.input.mouse_x, ui.input.mouse_y)
                && !field.contains(ui.input.mouse_x, ui.input.mouse_y)
            {
                self.picker = None;
            }
        }
        // The asset list: the project's assets, filtered by what is typed in the field's search.
        if let Some((field, path, weather)) = asset_popup {
            let line_h = 24.0;
            let shown = self.assets.len().clamp(1, 8);
            let ph = shown as f32 * line_h + space::SM;
            let below = field.bottom() + 2.0;
            let py = if below + ph <= content.bottom() { below } else { (field.y - ph - 2.0).max(content.y) };
            let pop = Rect::new(field.x, py, field.w, ph);
            ui.hit_regions.retain(|r| r.rect.intersect(&pop).is_none());
            ui.draw.set_clip(Some(bounds.clip_u32()));
            ui.draw.push_rect([pop.x, pop.y, pop.w, pop.h], color::SURFACE_0, color::ACCENT, 1.0, radius::SM);
            if self.assets.is_empty() {
                ui.draw.push_text(pop.x + 8.0, pop.y + 8.0, cap, color::TEXT_MUTED, "No project assets");
            }
            for (i, (id, name)) in self.assets.iter().take(shown).enumerate() {
                let rect = Rect::new(pop.x + 3.0, pop.y + 4.0 + i as f32 * line_h, pop.w - 6.0, line_h - 2.0);
                if ui.button_styled(
                    PanelId::Inspector,
                    &format!("details.asset.{path}.{i}"),
                    rect,
                    name,
                    false,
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
                        caret: 0,
                    };
                    command = Some(Self::set_command(&edit, selection, json!(id)));
                    self.asset_list = None;
                }
            }
            if ui.input.left_clicked
                && !pop.contains(ui.input.mouse_x, ui.input.mouse_y)
                && !field.contains(ui.input.mouse_x, ui.input.mouse_y)
            {
                self.asset_list = None;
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

/// The section a field path belongs to.
fn section_of(path: &str) -> String {
    match path.split_once('.') {
        Some((component, _)) => component.to_string(),
        None => "actor".to_string(),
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

/// The value a field starts with: fixed for the transform and visibility, and otherwise
/// what a new component or material gets.
pub fn default_for(path: &str, weather: bool) -> Option<Value> {
    use aether_core::world_doc::{
        AudioSourceRef, CameraDef, DecalDef, LightDef, MaterialGraphDef, MeshRef, NavAgentRef,
        NetworkReplicationComponent, PhysicsComponentRef, WaterVolumeDef, WeatherState,
    };
    if weather {
        return serde_json::to_value(WeatherState::default()).ok()?.get(path).cloned();
    }
    match path {
        "transform.translation" => return Some(json!([0.0, 0.0, 0.0])),
        "transform.rotation_deg" => return Some(json!([0.0, 0.0, 0.0])),
        "transform.scale" => return Some(json!([1.0, 1.0, 1.0])),
        "visible" => return Some(json!(true)),
        _ => {}
    }
    if let Some(rest) = path.strip_prefix("jiggle.chain.") {
        let field = rest.split_once('.')?.1;
        return aether_core::jiggle::EDITOR_PARAMS
            .iter()
            .find(|p| p.field == field)
            .map(|p| json!(p.default));
    }
    let (component, field) = path.split_once('.')?;
    // Identity and asset links have no sensible default to go back to.
    if matches!(field, "id" | "name" | "preset" | "asset_path" | "asset_id" | "bounds_min" | "bounds_max")
        || field.ends_with("asset_id")
        || field.starts_with("graph_")
        || field.starts_with("texture")
    {
        return None;
    }
    let doc = match component {
        "mesh" => serde_json::to_value(MeshRef::default()),
        "light" => serde_json::to_value(LightDef::default()),
        "camera" => serde_json::to_value(CameraDef::default()),
        "decal" => serde_json::to_value(DecalDef::default()),
        "water_volume" => serde_json::to_value(WaterVolumeDef::default()),
        "physics" => serde_json::to_value(PhysicsComponentRef::default()),
        "nav" => serde_json::to_value(NavAgentRef::default()),
        "audio" => serde_json::to_value(AudioSourceRef::default()),
        "network" => serde_json::to_value(NetworkReplicationComponent::default()),
        "jiggle" => serde_json::to_value(aether_core::jiggle_runtime::JiggleComponent::default()),
        "material" => serde_json::to_value(MaterialGraphDef::default()),
        _ => return None,
    }
    .ok()?;
    doc.get(field).filter(|v| !v.is_null()).cloned()
}

/// Fields that hold a project asset id or path.
fn is_asset_field(path: &str) -> bool {
    path.ends_with("asset_id") || path == "mesh.asset_path"
}

/// Value change per pixel of mouse travel while scrubbing.
fn scrub_step(kind: FieldKind, start: f64) -> f64 {
    match kind {
        FieldKind::Float { min, max } if (max - min).is_finite() && max - min < 1.0e5 => {
            ((max - min) / 300.0).clamp(0.0005, 5.0)
        }
        FieldKind::Float { .. } => 0.02 * start.abs().max(1.0),
        FieldKind::Int { min, max } if max - min <= 1000 => 0.2,
        FieldKind::Int { min, max } => (max - min) as f64 / 500.0,
        _ => 0.0,
    }
}

fn clamp_scrub(kind: FieldKind, v: f64) -> f64 {
    match kind {
        FieldKind::Float { min, max } => v.clamp(min, max),
        FieldKind::Int { min, max } => v.clamp(min as f64, max as f64),
        _ => v,
    }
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

#[cfg(test)]
mod jiggle_tests {
    use super::*;
    use aether_core::jiggle_demo_rig::{demo_scene, DEMO_CHARACTER};

    #[test]
    fn jiggle_section_lists_chain_fields_buttons_and_add_boxes() {
        let scene = demo_scene();
        let rows = DetailsPanel::rows(&scene, &[DEMO_CHARACTER], Some(DEMO_CHARACTER), false);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        for want in [
            "details.field.jiggle.enabled",
            "details.field.jiggle.wind",
            "details.field.jiggle.chain.0.preset",
            "details.field.jiggle.chain.0.stiffness",
            "details.field.jiggle.chain.0.damping",
            "details.field.jiggle.chain.0.angle_limit_deg",
            "details.field.jiggle.collider.2.radius",
            "details.field.jiggle.new_chain",
            "details.field.jiggle.new_collider",
        ] {
            assert!(ids.contains(&want), "missing row {want}");
        }
        assert!(!ids.contains(&"details.field.jiggle.document"), "the raw document is not a panel row");
        let buttons: Vec<(&str, &PanelCommand)> = rows
            .iter()
            .filter_map(|r| r.button.as_ref().map(|b| (b.0.as_str(), &b.2)))
            .collect();
        let remove_chain = buttons
            .iter()
            .find(|b| b.0 == "details.jiggle.remove_chain.0")
            .expect("remove chain button");
        assert_eq!(remove_chain.1.name, "jiggle_remove_chain");
        assert_eq!(remove_chain.1.args["chain"], 0);
        assert!(buttons.iter().any(|b| b.0 == "details.jiggle.remove_collider.2"));
        assert!(buttons.iter().any(|b| b.0 == "details.remove.jiggle"), "the section can be removed");
        assert_eq!(default_for("jiggle.chain.0.stiffness", false), Some(json!(0.55f32)));
        assert_eq!(default_for("jiggle.time_scale", false), Some(json!(1.0f32)));
    }
}
