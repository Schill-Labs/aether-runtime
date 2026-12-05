//! The editor's shortcut table: every shortcut is an action id with a chord, the defaults live
//! here, and a user's changes are kept as overrides (see `prefs_panel`). Two actions cannot
//! share a chord, so a rebind that would take another action's chord is refused.

use std::collections::BTreeMap;

pub const VK_CONTROL: u32 = 0x11;
pub const VK_SHIFT: u32 = 0x10;
pub const VK_MENU: u32 = 0x12;

/// A key with modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub vk: u32,
}

const NAMED: [(&str, u32); 22] = [
    ("Delete", 0x2E),
    ("End", 0x23),
    ("Home", 0x24),
    ("Tab", 0x09),
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Backspace", 0x08),
    ("Insert", 0x2D),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    (",", 0xBC),
    (".", 0xBE),
    ("-", 0xBD),
    ("=", 0xBB),
    ("[", 0xDB),
    ("]", 0xDD),
    ("/", 0xBF),
    ("`", 0xC0),
];

/// The name of a virtual key as shown to the user, if it is one a shortcut may use.
pub fn vk_name(vk: u32) -> Option<String> {
    if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) {
        return Some(char::from_u32(vk)?.to_string());
    }
    if (0x70..=0x87).contains(&vk) {
        return Some(format!("F{}", vk - 0x70 + 1));
    }
    NAMED.iter().find(|(_, v)| *v == vk).map(|(n, _)| (*n).to_string())
}

fn parse_vk(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    let mut chars = upper.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    NAMED
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| *v)
}

impl Chord {
    pub const fn new(ctrl: bool, shift: bool, alt: bool, vk: u32) -> Self {
        Self { ctrl, shift, alt, vk }
    }

    /// `Ctrl+Shift+Z`, `F11`, `Delete`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut chord = Self::new(false, false, false, 0);
        let parts: Vec<&str> = text.split('+').collect();
        // A literal plus or comma key ends the text with an empty part; handle "Ctrl++" as
        // unsupported (no default uses it).
        for (i, part) in parts.iter().enumerate() {
            let part = part.trim();
            if i + 1 == parts.len() {
                chord.vk = parse_vk(part)?;
            } else {
                match part.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => chord.ctrl = true,
                    "shift" => chord.shift = true,
                    "alt" => chord.alt = true,
                    _ => return None,
                }
            }
        }
        (chord.vk != 0).then_some(chord)
    }

    pub fn label(&self) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str("Ctrl+");
        }
        if self.shift {
            out.push_str("Shift+");
        }
        if self.alt {
            out.push_str("Alt+");
        }
        out.push_str(&vk_name(self.vk).unwrap_or_else(|| format!("#{}", self.vk)));
        out
    }
}

/// How an action behaves when a text box has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// Works even while typing (the palette, focus mode).
    Always,
    /// Only when no text box has the keyboard and no play session runs.
    Editing,
}

pub struct ActionDef {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub default: &'static str,
    pub when: When,
}

const fn a(id: &'static str, label: &'static str, group: &'static str, default: &'static str) -> ActionDef {
    ActionDef { id, label, group, default, when: When::Editing }
}

const fn always(id: &'static str, label: &'static str, group: &'static str, default: &'static str) -> ActionDef {
    ActionDef { id, label, group, default, when: When::Always }
}

macro_rules! bookmark_actions {
    ($($n:literal),*) => {
        [$(
            a(concat!("bookmark_set_", $n), concat!("Save view ", $n), "View", concat!("Ctrl+", $n)),
            a(concat!("bookmark_goto_", $n), concat!("Go to view ", $n), "View", $n),
        )*]
    };
}

const BOOKMARKS: [ActionDef; 18] = bookmark_actions!("1", "2", "3", "4", "5", "6", "7", "8", "9");

const BASE: [ActionDef; 30] = [
    a("undo", "Undo", "Edit", "Ctrl+Z"),
    a("redo", "Redo", "Edit", "Ctrl+Shift+Z"),
    a("redo_alt", "Redo (alternate)", "Edit", "Ctrl+Y"),
    a("duplicate", "Duplicate", "Edit", "Ctrl+D"),
    a("copy", "Copy objects", "Edit", "Ctrl+C"),
    a("cut", "Cut objects", "Edit", "Ctrl+X"),
    a("paste", "Paste objects", "Edit", "Ctrl+V"),
    a("delete", "Delete", "Edit", "Delete"),
    a("select_all", "Select all", "Edit", "Ctrl+A"),
    a("group", "Group", "Edit", "Ctrl+G"),
    a("ungroup", "Ungroup", "Edit", "Ctrl+Shift+G"),
    a("copy_properties", "Copy properties", "Edit", "Ctrl+Shift+C"),
    a("paste_properties", "Paste properties", "Edit", "Ctrl+Shift+V"),
    a("save", "Save scene", "File", "Ctrl+S"),
    a("new", "New scene", "File", "Ctrl+N"),
    a("tool_move", "Move tool", "Tools", "W"),
    a("tool_rotate", "Rotate tool", "Tools", "E"),
    a("tool_scale", "Scale tool", "Tools", "R"),
    a("toggle_space", "World or local axes", "Tools", "X"),
    a("toggle_snap", "Snapping on or off", "Tools", "Shift+Tab"),
    a("toggle_grid", "Show or hide the grid", "View", "Shift+G"),
    a("focus_selection", "Frame selection", "View", "F"),
    a("rename", "Rename", "Edit", "F2"),
    a("drop_to_floor", "Drop to floor", "Edit", "End"),
    a("pilot_camera", "Pilot the selected camera", "View", "Shift+P"),
    always("palette", "Command palette", "General", "Ctrl+K"),
    always("palette_alt", "Command palette (alternate)", "General", "Ctrl+P"),
    always("focus_mode", "Focus mode", "General", "F11"),
    always("preferences", "Preferences", "General", "Ctrl+,"),
    always("shortcuts", "Keyboard shortcuts", "General", "Ctrl+Alt+K"),
];

/// Every action, in the order the editor lists them.
pub fn actions() -> impl Iterator<Item = &'static ActionDef> {
    BASE.iter().chain(BOOKMARKS.iter())
}

pub fn action(id: &str) -> Option<&'static ActionDef> {
    actions().find(|a| a.id == id)
}

/// The default chords and the user's changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    overrides: BTreeMap<String, String>,
}

impl Keymap {
    pub fn from_overrides(overrides: &BTreeMap<String, String>) -> Self {
        let mut map = Self::default();
        for (id, text) in overrides {
            if action(id).is_some() && Chord::parse(text).is_some() {
                map.overrides.insert(id.clone(), text.clone());
            }
        }
        map
    }

    pub fn overrides(&self) -> &BTreeMap<String, String> {
        &self.overrides
    }

    pub fn chord(&self, id: &str) -> Option<Chord> {
        let def = action(id)?;
        let text = self.overrides.get(id).map_or(def.default, String::as_str);
        Chord::parse(text)
    }

    pub fn is_default(&self, id: &str) -> bool {
        !self.overrides.contains_key(id)
    }

    /// The action a chord runs.
    pub fn action_for(&self, chord: Chord) -> Option<&'static ActionDef> {
        actions().find(|a| self.chord(a.id) == Some(chord))
    }

    /// Another action that already uses `chord`.
    pub fn conflict(&self, id: &str, chord: Chord) -> Option<&'static ActionDef> {
        actions().find(|a| a.id != id && self.chord(a.id) == Some(chord))
    }

    /// Give `id` a new chord. Refused when another action uses it.
    pub fn set(&mut self, id: &str, chord: Chord) -> Result<(), String> {
        let def = action(id).ok_or_else(|| format!("no action {id}"))?;
        if let Some(other) = self.conflict(id, chord) {
            return Err(format!("{} is already {}", chord.label(), other.label));
        }
        if chord.label() == def.default {
            self.overrides.remove(id);
        } else {
            self.overrides.insert(id.to_string(), chord.label());
        }
        Ok(())
    }

    pub fn reset(&mut self, id: &str) {
        self.overrides.remove(id);
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }

    /// Pairs of actions that share a chord (a hand-edited file can cause it).
    pub fn conflicts(&self) -> Vec<(&'static str, &'static str)> {
        let all: Vec<_> = actions().collect();
        let mut out = Vec::new();
        for (i, x) in all.iter().enumerate() {
            for y in &all[i + 1..] {
                if self.chord(x.id).is_some() && self.chord(x.id) == self.chord(y.id) {
                    out.push((x.id, y.id));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_do_not_collide() {
        let map = Keymap::default();
        for a in actions() {
            assert!(Chord::parse(a.default).is_some(), "{} default {:?}", a.id, a.default);
        }
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
    }

    #[test]
    fn chords_round_trip() {
        let c = Chord::parse("Ctrl+Shift+Z").unwrap();
        assert_eq!(c, Chord::new(true, true, false, u32::from(b'Z')));
        assert_eq!(c.label(), "Ctrl+Shift+Z");
        assert_eq!(Chord::parse("F11").unwrap().label(), "F11");
        assert_eq!(Chord::parse("Ctrl+,").unwrap().label(), "Ctrl+,");
    }

    #[test]
    fn rebinding_refuses_a_taken_chord() {
        let mut map = Keymap::default();
        let err = map.set("tool_move", Chord::parse("Ctrl+S").unwrap()).unwrap_err();
        assert!(err.contains("Save scene"), "{err}");
        map.set("tool_move", Chord::parse("Q").unwrap()).unwrap();
        assert_eq!(map.chord("tool_move").unwrap().label(), "Q");
        assert_eq!(map.action_for(Chord::parse("Q").unwrap()).unwrap().id, "tool_move");
        assert!(map.action_for(Chord::parse("W").unwrap()).is_none());
        map.reset("tool_move");
        assert!(map.is_default("tool_move"));
    }
}
