//! Command palette: every editor command, found by name and run with typed arguments.

use crate::chrome::{fuzzy_score, UiAction, UiCommand, UI_COMMANDS};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_editor::{CommandSpec, ParamKind};
use aether_host::editor_commands;
use serde_json::{Map, Value};

const ROWS: usize = 14;
const ROW: f32 = 20.0;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;

#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub index: usize,
    /// The command whose arguments are being typed.
    pub arguments_for: Option<&'static str>,
    pub arguments: String,
    pub error: Option<String>,
}

/// Commands whose name, title and category hold every word of `query`.
pub fn matches(query: &str) -> Vec<&'static CommandSpec> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    editor_commands::all()
        .filter(|c| {
            let text = format!("{} {} {}", c.name, c.title, c.category).to_ascii_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
}

/// One line of the palette: an editor command, or an interface command (panel, tool, view).
#[derive(Clone, Copy, Debug)]
pub enum Entry {
    Host(&'static CommandSpec),
    Ui(&'static UiCommand),
}

/// What the user picked.
#[derive(Clone, Debug)]
pub enum Choice {
    /// An editor command with its arguments.
    Host(&'static str, Value),
    /// An interface command, run by the app.
    Ui(UiAction),
}

/// Every command and interface action that fuzzy-matches `query`, best first. With no query,
/// interface commands (panels, tools, layout) come first, then the editor commands.
pub fn entries(query: &str) -> Vec<Entry> {
    let mut scored: Vec<(u32, Entry)> = Vec::new();
    for ui in UI_COMMANDS {
        if let Some(score) = fuzzy_score(query, &ui.haystack()) {
            scored.push((score, Entry::Ui(ui)));
        }
    }
    for spec in editor_commands::all() {
        let text = format!("{} {} {}", spec.category, spec.title, spec.name);
        if let Some(score) = fuzzy_score(query, &text) {
            scored.push((score, Entry::Host(spec)));
        }
    }
    // Stable, so equal scores keep their listed order.
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, e)| e).collect()
}

/// `key=value key=[1, 2, 3]`, a JSON object, or the bare value of a command's one required
/// argument.
pub fn parse_arguments(spec: &CommandSpec, text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    if text.starts_with('{') {
        return serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"));
    }
    let value = |raw: &str| {
        let raw = raw.trim();
        serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
    };
    // Keys are the argument names followed by `=`; values run to the next key, so they may
    // contain spaces.
    let mut keys: Vec<(usize, usize, &str)> = Vec::new();
    for p in spec.params {
        let needle = format!("{}=", p.name);
        let mut from = 0;
        while let Some(at) = text[from..].find(&needle).map(|i| i + from) {
            if at == 0 || text[..at].ends_with(char::is_whitespace) {
                keys.push((at, at + needle.len(), p.name));
                break;
            }
            from = at + needle.len();
        }
    }
    keys.sort_unstable();
    let mut out = Map::new();
    if keys.first().is_none_or(|k| k.0 != 0) {
        let required: Vec<_> = spec.params.iter().filter(|p| p.required).collect();
        let [only] = required.as_slice() else {
            return Err(format!("write arguments as {}", usage(spec)));
        };
        if !keys.is_empty() {
            return Err(format!("write arguments as {}", usage(spec)));
        }
        let parsed = match only.kind {
            ParamKind::Text | ParamKind::Enum(_) => Value::String(text.to_string()),
            _ => value(text),
        };
        out.insert(only.name.to_string(), parsed);
    }
    for (i, &(_, start, name)) in keys.iter().enumerate() {
        let end = keys.get(i + 1).map_or(text.len(), |k| k.0);
        let raw = text[start..end].trim();
        let kind = spec.params.iter().find(|p| p.name == name).map(|p| p.kind);
        let parsed = match kind {
            Some(ParamKind::Text | ParamKind::Enum(_)) => {
                Value::String(raw.trim_matches('"').to_string())
            }
            _ => value(raw),
        };
        out.insert(name.to_string(), parsed);
    }
    Ok(Value::Object(out))
}

pub fn usage(spec: &CommandSpec) -> String {
    spec.params
        .iter()
        .map(|p| {
            if p.required {
                format!("{}=", p.name)
            } else {
                format!("[{}=]", p.name)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl CommandPalette {
    pub fn show(&mut self) {
        *self = Self {
            open: true,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn choose(&mut self, spec: &'static CommandSpec) -> Option<(&'static str, Value)> {
        if spec.params.iter().any(|p| p.required) {
            self.arguments_for = Some(spec.name);
            self.arguments.clear();
            self.error = None;
            None
        } else {
            self.close();
            Some((spec.name, Value::Object(Map::new())))
        }
    }

    /// Draw over `area` and consume this frame's typing. Returns what to run.
    pub fn render(&mut self, ui: &mut UiBuilder, area: Rect) -> Option<Choice> {
        if !self.open {
            return None;
        }
        let w = (area.w - 40.0).clamp(200.0, 620.0);
        let h = ROW * (ROWS as f32 + 3.0);
        let bounds = Rect::new(area.x + (area.w - w) * 0.5, area.y + 24.0, w, h.min(area.h));
        ui.draw.set_clip(None);
        // The palette is modal: whatever it covers cannot be clicked.
        ui.hit_regions.retain(|r| r.rect.intersect(&bounds).is_none());
        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            ui.palette.bg_panel,
            ui.palette.accent_cyan,
            1.5,
            4.0,
        );
        let x = bounds.x + 8.0;
        let mut y = bounds.y + 6.0;

        if let Some(spec) = self.arguments_for.and_then(editor_commands::find) {
            for &c in ui.input.typed_chars.iter().filter(|c| !c.is_control()) {
                self.arguments.push(c);
            }
            if ui.input.backspace {
                self.arguments.pop();
            }
            ui.label(x, y, ui.palette.accent_cyan, spec.title);
            ui.label(x, y + ROW, ui.palette.text_muted, &usage(spec));
            ui.label(
                x,
                y + 2.0 * ROW,
                ui.palette.text_primary,
                &format!("> {}_", self.arguments),
            );
            for (i, p) in spec.params.iter().enumerate() {
                ui.label(
                    x,
                    y + (3.0 + i as f32) * ROW,
                    ui.palette.text_muted,
                    &format!("{}: {}", p.name, p.doc),
                );
            }
            if let Some(e) = &self.error {
                ui.label(x, bounds.bottom() - ROW, ui.palette.accent_amber, e);
            }
            if ui.input.enter {
                match parse_arguments(spec, &self.arguments) {
                    Ok(args) => return Some(Choice::Host(spec.name, args)),
                    Err(e) => self.error = Some(e),
                }
            }
            return None;
        }

        let before = self.query.len();
        for &c in ui.input.typed_chars.iter().filter(|c| !c.is_control()) {
            self.query.push(c);
        }
        if ui.input.backspace {
            self.query.pop();
        }
        if before != self.query.len() {
            self.index = 0;
        }
        let found = entries(&self.query);
        if ui.input.just_pressed_keys.contains(&VK_DOWN) {
            self.index += 1;
        }
        if ui.input.just_pressed_keys.contains(&VK_UP) {
            self.index = self.index.saturating_sub(1);
        }
        self.index = self.index.min(found.len().saturating_sub(1));
        ui.label(
            x,
            y,
            ui.palette.text_primary,
            &format!("> {}_   ({} results)", self.query, found.len()),
        );
        y += ROW * 1.4;
        let first = self.index.saturating_sub(ROWS - 1);
        let mut chosen = None;
        for (i, entry) in found.iter().enumerate().skip(first).take(ROWS) {
            let row = Rect::new(x, y, bounds.w - 16.0, ROW - 2.0);
            if row.bottom() > bounds.bottom() {
                break;
            }
            let (id, label) = match entry {
                Entry::Host(spec) => (
                    format!("palette.{}", spec.name),
                    format!("{}: {}  -  {}", spec.category, spec.title, spec.name),
                ),
                Entry::Ui(c) if c.keys.is_empty() => (
                    format!("palette.{}", c.id),
                    format!("{}: {}", c.category, c.title),
                ),
                Entry::Ui(c) => (
                    format!("palette.{}", c.id),
                    format!("{}: {}  -  {}", c.category, c.title, c.keys),
                ),
            };
            if ui.button(PanelId::Viewport, &id, row, &label, i == self.index) {
                chosen = Some(*entry);
            }
            y += ROW;
        }
        if ui.input.enter {
            chosen = found.get(self.index).copied();
        }
        match chosen? {
            Entry::Host(spec) => self
                .choose(spec)
                .map(|(name, args)| Choice::Host(name, args)),
            Entry::Ui(c) => {
                self.close();
                Some(Choice::Ui(c.action))
            }
        }
    }
}
