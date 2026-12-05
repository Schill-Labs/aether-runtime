//! Data-driven action & axis input system with:
//! - Keyboard, mouse (including raw mouse look with sensitivity, ADS multiplier, and Y inversion)
//! - Gamepads (XInput 4-slot snapshots + generic USB HID report parser + rumble state)
//! - Triggers: Down, Pressed, Released, Tap, Hold (with progress), DoubleTap, Chord (with
//!   single-button hold suppression), and HoldOrToggle
//! - Stacked contexts (`on_foot`, `vehicle`, `build_mode`, `menu`) with `blocks_lower`
//! - Runtime rebinding with conflict detection, swap support, and atomic JSON settings persistence
//! - Dynamic prompt glyphs (`KBM` / `Xbox` / `PlayStation` / `Generic`)
//! - Nanosecond event-to-action latency tracker

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

/// Single process-wide monotonic nanosecond clock shared by Win32 window messages
/// and [`GameInputSystem`] so event-to-action and event-to-effect latencies never mismatch.
pub fn monotonic_now_ns() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

// ============================================================================
// Input Sources, Triggers & Data-Driven Map Schema
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCode {
    W, A, S, D, Q, E, R, F, G, T, Y, U, I, O, P, B, C, Z, X, V, M, K, J, L, N, H,
    Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8,
    Space, LShift, LCtrl, LAlt, Tab, Escape, Enter, Backspace,
    Up, Down, Left, Right,
    F1, F2, F3, F4, F10,
}

impl KeyCode {
    pub fn from_win32_vk(vk: u32) -> Option<Self> {
        match vk {
            0x57 => Some(Self::W),
            0x41 => Some(Self::A),
            0x53 => Some(Self::S),
            0x44 => Some(Self::D),
            0x51 => Some(Self::Q),
            0x45 => Some(Self::E),
            0x52 => Some(Self::R),
            0x46 => Some(Self::F),
            0x47 => Some(Self::G),
            0x54 => Some(Self::T),
            0x59 => Some(Self::Y),
            0x55 => Some(Self::U),
            0x49 => Some(Self::I),
            0x4F => Some(Self::O),
            0x50 => Some(Self::P),
            0x42 => Some(Self::B),
            0x43 => Some(Self::C),
            0x5A => Some(Self::Z),
            0x58 => Some(Self::X),
            0x56 => Some(Self::V),
            0x4D => Some(Self::M),
            0x4B => Some(Self::K),
            0x4A => Some(Self::J),
            0x4C => Some(Self::L),
            0x4E => Some(Self::N),
            0x48 => Some(Self::H),
            0x31 => Some(Self::Digit1),
            0x32 => Some(Self::Digit2),
            0x33 => Some(Self::Digit3),
            0x34 => Some(Self::Digit4),
            0x35 => Some(Self::Digit5),
            0x36 => Some(Self::Digit6),
            0x37 => Some(Self::Digit7),
            0x38 => Some(Self::Digit8),
            0x20 => Some(Self::Space),
            0x10 | 0xA0 => Some(Self::LShift),
            0x11 | 0xA2 => Some(Self::LCtrl),
            0x12 | 0xA4 => Some(Self::LAlt),
            0x09 => Some(Self::Tab),
            0x1B => Some(Self::Escape),
            0x0D => Some(Self::Enter),
            0x08 => Some(Self::Backspace),
            0x26 => Some(Self::Up),
            0x28 => Some(Self::Down),
            0x25 => Some(Self::Left),
            0x27 => Some(Self::Right),
            0x70 => Some(Self::F1),
            0x71 => Some(Self::F2),
            0x72 => Some(Self::F3),
            0x73 => Some(Self::F4),
            0x79 => Some(Self::F10),
            _ => None,
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::W => "W", Self::A => "A", Self::S => "S", Self::D => "D",
            Self::Q => "Q", Self::E => "E", Self::R => "R", Self::F => "F",
            Self::G => "G", Self::T => "T", Self::Y => "Y", Self::U => "U",
            Self::I => "I", Self::O => "O", Self::P => "P", Self::B => "B",
            Self::C => "C", Self::Z => "Z", Self::X => "X", Self::V => "V",
            Self::M => "M", Self::K => "K", Self::J => "J", Self::L => "L",
            Self::N => "N", Self::H => "H",
            Self::Digit1 => "1", Self::Digit2 => "2", Self::Digit3 => "3", Self::Digit4 => "4",
            Self::Digit5 => "5", Self::Digit6 => "6", Self::Digit7 => "7", Self::Digit8 => "8",
            Self::Space => "SPACE", Self::LShift => "SHIFT", Self::LCtrl => "CTRL",
            Self::LAlt => "ALT", Self::Tab => "TAB", Self::Escape => "ESC",
            Self::Enter => "ENTER", Self::Backspace => "BKSP",
            Self::Up => "UP", Self::Down => "DOWN", Self::Left => "LEFT", Self::Right => "RIGHT",
            Self::F1 => "F1", Self::F2 => "F2", Self::F3 => "F3", Self::F4 => "F4",
            Self::F10 => "F10",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseBtn {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseBtn {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Left => "LMB",
            Self::Right => "RMB",
            Self::Middle => "MMB",
            Self::Back => "MB4",
            Self::Forward => "MB5",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadBtn {
    South, // A / Cross
    East,  // B / Circle
    West,  // X / Square
    North, // Y / Triangle
    LB,
    RB,
    L3,
    R3,
    Start,
    Select,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

impl GamepadBtn {
    pub fn display_label(self, device: ActiveInputDevice) -> &'static str {
        match (device, self) {
            (ActiveInputDevice::GamepadPlayStation, Self::South) => "CROSS",
            (ActiveInputDevice::GamepadPlayStation, Self::East) => "CIRCLE",
            (ActiveInputDevice::GamepadPlayStation, Self::West) => "SQUARE",
            (ActiveInputDevice::GamepadPlayStation, Self::North) => "TRIANGLE",
            (ActiveInputDevice::GamepadPlayStation, Self::LB) => "L1",
            (ActiveInputDevice::GamepadPlayStation, Self::RB) => "R1",
            (_, Self::South) => "A",
            (_, Self::East) => "B",
            (_, Self::West) => "X",
            (_, Self::North) => "Y",
            (_, Self::LB) => "LB",
            (_, Self::RB) => "RB",
            (_, Self::L3) => "L3",
            (_, Self::R3) => "R3",
            (_, Self::Start) => "MENU",
            (_, Self::Select) => "VIEW",
            (_, Self::DpadUp) => "D-UP",
            (_, Self::DpadDown) => "D-DOWN",
            (_, Self::DpadLeft) => "D-LEFT",
            (_, Self::DpadRight) => "D-RIGHT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadAxisKind {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InputSourceKind {
    Key(KeyCode),
    MouseButton(MouseBtn),
    GamepadButton(GamepadBtn),
    GamepadAxis(GamepadAxisKind),
}

impl InputSourceKind {
    pub fn is_gamepad(&self) -> bool {
        matches!(self, Self::GamepadButton(_) | Self::GamepadAxis(_))
    }

    pub fn display_label(&self, device: ActiveInputDevice) -> String {
        match self {
            Self::Key(k) => k.display_label().to_string(),
            Self::MouseButton(b) => b.display_label().to_string(),
            Self::GamepadButton(b) => b.display_label(device).to_string(),
            Self::GamepadAxis(a) => match a {
                GamepadAxisKind::LeftX | GamepadAxisKind::LeftY => "LS".to_string(),
                GamepadAxisKind::RightX | GamepadAxisKind::RightY => "RS".to_string(),
                GamepadAxisKind::LeftTrigger => {
                    if device == ActiveInputDevice::GamepadPlayStation { "L2" } else { "LT" }.to_string()
                }
                GamepadAxisKind::RightTrigger => {
                    if device == ActiveInputDevice::GamepadPlayStation { "R2" } else { "RT" }.to_string()
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "trigger", rename_all = "snake_case")]
pub enum TriggerKind {
    #[default]
    Down,
    Pressed,
    Released,
    Tap {
        max_sec: f32,
    },
    Hold {
        duration_sec: f32,
    },
    DoubleTap {
        window_sec: f32,
    },
    Chord {
        secondary: InputSourceKind,
        window_sec: f32,
    },
    HoldOrToggle {
        toggle: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionBindingDef {
    pub action: String,
    pub source: InputSourceKind,
    #[serde(default)]
    pub trigger: TriggerKind,
    #[serde(default = "default_one")]
    pub scale: f32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputContextDef {
    pub name: String,
    pub blocks_lower: bool,
    pub bindings: Vec<ActionBindingDef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputMapDoc {
    pub version: u32,
    pub contexts: Vec<InputContextDef>,
}

impl Default for InputMapDoc {
    fn default() -> Self {
        Self::default_action_map()
    }
}

impl InputMapDoc {
    /// Simple, conventional default engine action map (no chords; no hold/double-tap variants on R
    /// or MMB; games supply their own bindings via external config).
    pub fn default_action_map() -> Self {
        let on_foot = InputContextDef {
            name: "on_foot".to_string(),
            blocks_lower: false,
            bindings: vec![
                // Movement axes (KBM + Gamepad)
                ActionBindingDef { action: "move_y".into(), source: InputSourceKind::Key(KeyCode::W), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "move_y".into(), source: InputSourceKind::Key(KeyCode::S), trigger: TriggerKind::Down, scale: -1.0 },
                ActionBindingDef { action: "move_x".into(), source: InputSourceKind::Key(KeyCode::D), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "move_x".into(), source: InputSourceKind::Key(KeyCode::A), trigger: TriggerKind::Down, scale: -1.0 },
                ActionBindingDef { action: "move_x".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::LeftX), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "move_y".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::LeftY), trigger: TriggerKind::Down, scale: 1.0 },
                // Look axes (Gamepad right stick; mouse look handled via raw deltas)
                ActionBindingDef { action: "look_x".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::RightX), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "look_y".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::RightY), trigger: TriggerKind::Down, scale: 1.0 },
                // Simple conventional bindings (no chords, no hold/double-tap on R or MMB)
                ActionBindingDef { action: "sprint".into(), source: InputSourceKind::Key(KeyCode::LShift), trigger: TriggerKind::HoldOrToggle { toggle: false }, scale: 1.0 },
                ActionBindingDef { action: "sprint".into(), source: InputSourceKind::GamepadButton(GamepadBtn::L3), trigger: TriggerKind::HoldOrToggle { toggle: false }, scale: 1.0 },
                ActionBindingDef { action: "crouch".into(), source: InputSourceKind::Key(KeyCode::LCtrl), trigger: TriggerKind::HoldOrToggle { toggle: true }, scale: 1.0 },
                ActionBindingDef { action: "crouch".into(), source: InputSourceKind::GamepadButton(GamepadBtn::R3), trigger: TriggerKind::HoldOrToggle { toggle: true }, scale: 1.0 },
                ActionBindingDef { action: "jump".into(), source: InputSourceKind::Key(KeyCode::Space), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "jump".into(), source: InputSourceKind::GamepadButton(GamepadBtn::South), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "fire".into(), source: InputSourceKind::MouseButton(MouseBtn::Left), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "fire".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::RightTrigger), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "aim".into(), source: InputSourceKind::MouseButton(MouseBtn::Right), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "aim".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::LeftTrigger), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "reload".into(), source: InputSourceKind::Key(KeyCode::R), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "reload".into(), source: InputSourceKind::GamepadButton(GamepadBtn::North), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "interact".into(), source: InputSourceKind::Key(KeyCode::E), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "interact".into(), source: InputSourceKind::GamepadButton(GamepadBtn::West), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "ping".into(), source: InputSourceKind::MouseButton(MouseBtn::Middle), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "ping".into(), source: InputSourceKind::GamepadButton(GamepadBtn::RB), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "quick_wheel".into(), source: InputSourceKind::Key(KeyCode::Q), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "quick_wheel".into(), source: InputSourceKind::GamepadButton(GamepadBtn::DpadUp), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "inventory_toggle".into(), source: InputSourceKind::Key(KeyCode::Tab), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "inventory_toggle".into(), source: InputSourceKind::GamepadButton(GamepadBtn::Select), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "map_toggle".into(), source: InputSourceKind::Key(KeyCode::M), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "build_toggle".into(), source: InputSourceKind::Key(KeyCode::B), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "settings_toggle".into(), source: InputSourceKind::Key(KeyCode::F2), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "pause".into(), source: InputSourceKind::Key(KeyCode::Escape), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "pause".into(), source: InputSourceKind::GamepadButton(GamepadBtn::Start), trigger: TriggerKind::Pressed, scale: 1.0 },
            ],
        };

        let vehicle = InputContextDef {
            name: "vehicle".to_string(),
            blocks_lower: true,
            bindings: vec![
                ActionBindingDef { action: "throttle".into(), source: InputSourceKind::Key(KeyCode::W), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "throttle".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::RightTrigger), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "brake".into(), source: InputSourceKind::Key(KeyCode::S), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "steer".into(), source: InputSourceKind::Key(KeyCode::D), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "steer".into(), source: InputSourceKind::Key(KeyCode::A), trigger: TriggerKind::Down, scale: -1.0 },
                ActionBindingDef { action: "steer".into(), source: InputSourceKind::GamepadAxis(GamepadAxisKind::LeftX), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "handbrake".into(), source: InputSourceKind::Key(KeyCode::Space), trigger: TriggerKind::Down, scale: 1.0 },
                ActionBindingDef { action: "exit_vehicle".into(), source: InputSourceKind::Key(KeyCode::F), trigger: TriggerKind::Pressed, scale: 1.0 },
            ],
        };

        let build_mode = InputContextDef {
            name: "build_mode".to_string(),
            blocks_lower: false,
            bindings: vec![
                ActionBindingDef { action: "build_place".into(), source: InputSourceKind::MouseButton(MouseBtn::Left), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "build_cancel".into(), source: InputSourceKind::MouseButton(MouseBtn::Right), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "build_rotate".into(), source: InputSourceKind::Key(KeyCode::R), trigger: TriggerKind::Pressed, scale: 1.0 },
            ],
        };

        let menu = InputContextDef {
            name: "menu".to_string(),
            blocks_lower: true,
            bindings: vec![
                ActionBindingDef { action: "ui_confirm".into(), source: InputSourceKind::Key(KeyCode::Enter), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "ui_confirm".into(), source: InputSourceKind::GamepadButton(GamepadBtn::South), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "ui_cancel".into(), source: InputSourceKind::Key(KeyCode::Escape), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "ui_cancel".into(), source: InputSourceKind::GamepadButton(GamepadBtn::East), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "tab_prev".into(), source: InputSourceKind::Key(KeyCode::Q), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "tab_prev".into(), source: InputSourceKind::GamepadButton(GamepadBtn::LB), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "tab_next".into(), source: InputSourceKind::Key(KeyCode::E), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "tab_next".into(), source: InputSourceKind::GamepadButton(GamepadBtn::RB), trigger: TriggerKind::Pressed, scale: 1.0 },
                ActionBindingDef { action: "inventory_toggle".into(), source: InputSourceKind::Key(KeyCode::Tab), trigger: TriggerKind::Pressed, scale: 1.0 },
            ],
        };

        Self {
            version: 1,
            contexts: vec![on_foot, vehicle, build_mode, menu],
        }
    }
}

// ============================================================================
// Gamepad State (XInput + Generic HID Report Parser) & Active Device Glyphs
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveInputDevice {
    #[default]
    KeyboardMouse,
    GamepadXbox,
    GamepadPlayStation,
    GamepadGeneric,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputGlyph {
    pub action: String,
    pub label: String,
    pub shape: String, // "keycap", "mouse", "circle_button", "bumper", "stick"
    pub device: ActiveInputDevice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GamepadState {
    pub connected: bool,
    pub device_kind: ActiveInputDevice,
    pub left_stick: [f32; 2],
    pub right_stick: [f32; 2],
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub buttons_mask: u32,
}

impl GamepadState {
    pub fn button_bit(btn: GamepadBtn) -> u32 {
        1u32 << (btn as u32)
    }

    pub fn set_button(&mut self, btn: GamepadBtn, down: bool) {
        let bit = Self::button_bit(btn);
        if down {
            self.buttons_mask |= bit;
        } else {
            self.buttons_mask &= !bit;
        }
    }

    pub fn is_button_down(&self, btn: GamepadBtn) -> bool {
        (self.buttons_mask & Self::button_bit(btn)) != 0
    }
}

/// Parse a generic USB HID / DualSense / DS4 standard 8+ byte gamepad report into [`GamepadState`].
pub fn parse_generic_hid_gamepad_report(report: &[u8], is_playstation: bool) -> Option<GamepadState> {
    if report.len() < 8 {
        return None;
    }
    // Skip optional report ID byte (common 0x01 prefix on USB HID DualSense/DS4/generic reports).
    let off = if report.len() >= 10 && report[0] == 0x01 { 1 } else { 0 };
    let norm_u8 = |b: u8| -> f32 { ((f32::from(b) - 127.5) / 127.5).clamp(-1.0, 1.0) };
    let lx = norm_u8(report[off]);
    let ly = -norm_u8(report[off + 1]);
    let rx = norm_u8(report[off + 2]);
    let ry = -norm_u8(report[off + 3]);

    let b0 = report[off + 4];
    let b1 = report[off + 5];
    let hat = b0 & 0x0F;

    let mut gp = GamepadState {
        connected: true,
        device_kind: if is_playstation {
            ActiveInputDevice::GamepadPlayStation
        } else {
            ActiveInputDevice::GamepadGeneric
        },
        left_stick: [lx, ly],
        right_stick: [rx, ry],
        left_trigger: if report.len() > off + 7 { f32::from(report[off + 7]) / 255.0 } else { 0.0 },
        right_trigger: if report.len() > off + 8 { f32::from(report[off + 8]) / 255.0 } else { 0.0 },
        buttons_mask: 0,
    };

    // Standard HID hat switch (0=N, 1=NE, 2=E, 3=SE, 4=S, 5=SW, 6=W, 7=NW, 8=center)
    gp.set_button(GamepadBtn::DpadUp, matches!(hat, 0 | 1 | 7));
    gp.set_button(GamepadBtn::DpadRight, matches!(hat, 1..=3));
    gp.set_button(GamepadBtn::DpadDown, matches!(hat, 3..=5));
    gp.set_button(GamepadBtn::DpadLeft, matches!(hat, 5..=7));

    gp.set_button(GamepadBtn::West, (b0 & 0x10) != 0);
    gp.set_button(GamepadBtn::South, (b0 & 0x20) != 0);
    gp.set_button(GamepadBtn::East, (b0 & 0x40) != 0);
    gp.set_button(GamepadBtn::North, (b0 & 0x80) != 0);

    gp.set_button(GamepadBtn::LB, (b1 & 0x01) != 0);
    gp.set_button(GamepadBtn::RB, (b1 & 0x02) != 0);
    gp.set_button(GamepadBtn::Select, (b1 & 0x10) != 0);
    gp.set_button(GamepadBtn::Start, (b1 & 0x20) != 0);
    gp.set_button(GamepadBtn::L3, (b1 & 0x40) != 0);
    gp.set_button(GamepadBtn::R3, (b1 & 0x80) != 0);
    Some(gp)
}

// ============================================================================
// Settings File, Rebinding & Conflict Detection
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RebindOverride {
    pub context: String,
    pub action: String,
    pub is_gamepad: bool,
    pub source: InputSourceKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputSettingsFile {
    pub version: u32,
    pub mouse_sensitivity: f32,
    pub ads_sensitivity_mult: f32,
    pub invert_y: bool,
    pub stick_deadzone: f32,
    pub stick_response_power: f32,
    pub overrides: Vec<RebindOverride>,
}

impl Default for InputSettingsFile {
    fn default() -> Self {
        Self {
            version: 1,
            mouse_sensitivity: 1.0,
            ads_sensitivity_mult: 0.65,
            invert_y: false,
            stick_deadzone: 0.15,
            stick_response_power: 1.8,
            overrides: Vec::new(),
        }
    }
}

impl InputSettingsFile {
    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create settings directory: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize input settings: {e}"))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("failed to write temp settings file: {e}"))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| format!("failed to atomically replace settings file: {e}"))?;
        Ok(())
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read input settings '{}': {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("invalid input settings JSON '{}': {e}", path.display()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebindConflict {
    pub context: String,
    pub action: String,
    pub source: InputSourceKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebindResult {
    pub applied: bool,
    pub swapped_with: Option<String>,
    pub conflicts: Vec<RebindConflict>,
}

// ============================================================================
// Raw Events, Latency Tracker & Live Input System
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawInputEvent {
    Key { key: KeyCode, down: bool, timestamp_ns: u64 },
    MouseButton { button: MouseBtn, down: bool, timestamp_ns: u64 },
    MouseDelta { dx: f32, dy: f32, timestamp_ns: u64 },
    MouseMove { x: f32, y: f32, timestamp_ns: u64 },
    MouseWheel { delta: f32, timestamp_ns: u64 },
    Gamepad(GamepadState, u64),
    FocusLost { timestamp_ns: u64 },
}

impl RawInputEvent {
    pub fn timestamp_ns(&self) -> u64 {
        match *self {
            Self::Key { timestamp_ns, .. }
            | Self::MouseButton { timestamp_ns, .. }
            | Self::MouseDelta { timestamp_ns, .. }
            | Self::MouseMove { timestamp_ns, .. }
            | Self::MouseWheel { timestamp_ns, .. }
            | Self::Gamepad(_, timestamp_ns)
            | Self::FocusLost { timestamp_ns } => timestamp_ns,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionEvent {
    pub context: String,
    pub action: String,
    pub value: f32,
    pub hold_progress: f32,
    pub latency_us: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InputLatencyStats {
    pub sample_count: usize,
    pub p50_us: f64,
    pub p95_us: f64,
    pub max_us: f64,
    pub mean_us: f64,
}

#[derive(Clone, Debug)]
struct SourceTiming {
    down: bool,
    prev_down: bool,
    press_time_s: f64,
    last_release_time_s: f64,
    last_tap_time_s: f64,
    hold_fired: bool,
    chord_suppressed: bool,
    last_event_ns: u64,
}

impl Default for SourceTiming {
    fn default() -> Self {
        Self {
            down: false,
            prev_down: false,
            press_time_s: -10.0,
            last_release_time_s: -10.0,
            last_tap_time_s: -10.0,
            hold_fired: false,
            chord_suppressed: false,
            last_event_ns: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GameInputSystem {
    pub map: InputMapDoc,
    pub settings: InputSettingsFile,
    pub active_device: ActiveInputDevice,
    context_stack: Vec<String>,
    raw_values: HashMap<InputSourceKind, f32>,
    timings: HashMap<InputSourceKind, SourceTiming>,
    toggle_states: HashMap<String, bool>,
    raw_mouse_delta: [f32; 2],
    wheel_delta: f32,
    sim_time_s: f64,
    latency_samples_us: VecDeque<f64>,
    effect_latency_samples_us: VecDeque<f64>,
    pub rumble: [f32; 2], // [low_freq, high_freq] in 0..1
}

impl Default for GameInputSystem {
    fn default() -> Self {
        Self::new(InputMapDoc::default_action_map())
    }
}

impl GameInputSystem {
    pub fn new(map: InputMapDoc) -> Self {
        Self {
            map,
            settings: InputSettingsFile::default(),
            active_device: ActiveInputDevice::KeyboardMouse,
            context_stack: vec!["on_foot".to_string()],
            raw_values: HashMap::new(),
            timings: HashMap::new(),
            toggle_states: HashMap::new(),
            raw_mouse_delta: [0.0, 0.0],
            wheel_delta: 0.0,
            sim_time_s: 0.0,
            latency_samples_us: VecDeque::with_capacity(1024),
            effect_latency_samples_us: VecDeque::with_capacity(1024),
            rumble: [0.0, 0.0],
        }
    }

    pub fn now_ns(&self) -> u64 {
        monotonic_now_ns()
    }

    /// Release all currently held keys, mouse buttons, gamepad inputs, and deltas
    /// (called automatically on window focus loss so held inputs never stick).
    pub fn release_all(&mut self) {
        self.raw_values.clear();
        for t in self.timings.values_mut() {
            t.down = false;
            t.prev_down = false;
            t.hold_fired = false;
            t.chord_suppressed = false;
        }
        self.raw_mouse_delta = [0.0, 0.0];
        self.wheel_delta = 0.0;
    }

    pub fn push_context(&mut self, name: impl Into<String>) {
        let n = name.into();
        if self.context_stack.last().map(String::as_str) != Some(n.as_str()) {
            self.context_stack.push(n);
        }
    }

    pub fn pop_context(&mut self) -> Option<String> {
        if self.context_stack.len() > 1 {
            self.context_stack.pop()
        } else {
            None
        }
    }

    pub fn active_contexts(&self) -> &[String] {
        &self.context_stack
    }

    pub fn feed_event(&mut self, ev: RawInputEvent) {
        match ev {
            RawInputEvent::Key { key, down, timestamp_ns } => {
                self.active_device = ActiveInputDevice::KeyboardMouse;
                self.set_digital(InputSourceKind::Key(key), down, timestamp_ns);
            }
            RawInputEvent::MouseButton { button, down, timestamp_ns } => {
                self.active_device = ActiveInputDevice::KeyboardMouse;
                self.set_digital(InputSourceKind::MouseButton(button), down, timestamp_ns);
            }
            RawInputEvent::MouseDelta { dx, dy, .. } => {
                if dx.is_finite() && dy.is_finite() {
                    self.active_device = ActiveInputDevice::KeyboardMouse;
                    self.raw_mouse_delta[0] += dx;
                    self.raw_mouse_delta[1] += dy;
                }
            }
            RawInputEvent::MouseMove { .. } => {
                self.active_device = ActiveInputDevice::KeyboardMouse;
            }
            RawInputEvent::MouseWheel { delta, .. } => {
                if delta.is_finite() {
                    self.wheel_delta += delta;
                }
            }
            RawInputEvent::FocusLost { .. } => {
                self.release_all();
            }
            RawInputEvent::Gamepad(gp, timestamp_ns) => {
                if !gp.connected {
                    return;
                }
                let ls = self.apply_stick_deadzone(gp.left_stick);
                let rs = self.apply_stick_deadzone(gp.right_stick);
                if gp.buttons_mask != 0
                    || ls[0].abs() > 0.05
                    || ls[1].abs() > 0.05
                    || rs[0].abs() > 0.05
                    || rs[1].abs() > 0.05
                    || gp.left_trigger > 0.1
                    || gp.right_trigger > 0.1
                {
                    self.active_device = if gp.device_kind == ActiveInputDevice::KeyboardMouse {
                        ActiveInputDevice::GamepadXbox
                    } else {
                        gp.device_kind
                    };
                }
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::LeftX), ls[0]);
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::LeftY), ls[1]);
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::RightX), rs[0]);
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::RightY), rs[1]);
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::LeftTrigger), gp.left_trigger.clamp(0.0, 1.0));
                self.raw_values.insert(InputSourceKind::GamepadAxis(GamepadAxisKind::RightTrigger), gp.right_trigger.clamp(0.0, 1.0));

                let all_btns = [
                    GamepadBtn::South, GamepadBtn::East, GamepadBtn::West, GamepadBtn::North,
                    GamepadBtn::LB, GamepadBtn::RB, GamepadBtn::L3, GamepadBtn::R3,
                    GamepadBtn::Start, GamepadBtn::Select,
                    GamepadBtn::DpadUp, GamepadBtn::DpadDown, GamepadBtn::DpadLeft, GamepadBtn::DpadRight,
                ];
                for btn in all_btns {
                    self.set_digital(InputSourceKind::GamepadButton(btn), gp.is_button_down(btn), timestamp_ns);
                }
            }
        }
    }

    fn set_digital(&mut self, src: InputSourceKind, down: bool, timestamp_ns: u64) {
        self.raw_values.insert(src, if down { 1.0 } else { 0.0 });
        let t = self.timings.entry(src).or_default();
        if down && !t.down {
            t.press_time_s = self.sim_time_s;
            t.hold_fired = false;
            t.chord_suppressed = false;
        } else if !down && t.down {
            t.last_release_time_s = self.sim_time_s;
        }
        t.down = down;
        t.last_event_ns = timestamp_ns;
    }

    pub fn apply_stick_deadzone(&self, raw: [f32; 2]) -> [f32; 2] {
        let x = if raw[0].is_finite() { raw[0].clamp(-1.0, 1.0) } else { 0.0 };
        let y = if raw[1].is_finite() { raw[1].clamp(-1.0, 1.0) } else { 0.0 };
        let len = (x * x + y * y).sqrt();
        let dz = self.settings.stick_deadzone.clamp(0.0, 0.9);
        if len <= dz {
            return [0.0, 0.0];
        }
        let norm = ((len - dz) / (1.0 - dz)).clamp(0.0, 1.0);
        let curved = norm.powf(self.settings.stick_response_power.clamp(0.5, 4.0));
        [(x / len) * curved, (y / len) * curved]
    }

    /// Consume accumulated raw mouse look delta with sensitivity, ADS multiplier, and Y inversion.
    pub fn consume_mouse_look(&mut self, is_ads: bool) -> [f32; 2] {
        let sens = self.settings.mouse_sensitivity.clamp(0.05, 5.0)
            * if is_ads {
                self.settings.ads_sensitivity_mult.clamp(0.1, 2.0)
            } else {
                1.0
            };
        let dx = self.raw_mouse_delta[0] * sens;
        let dy_sign = if self.settings.invert_y { -1.0 } else { 1.0 };
        let dy = self.raw_mouse_delta[1] * sens * dy_sign;
        self.raw_mouse_delta = [0.0, 0.0];
        [dx, dy]
    }

    pub fn consume_wheel(&mut self) -> f32 {
        let w = self.wheel_delta;
        self.wheel_delta = 0.0;
        w
    }

    /// Advance input state by `dt` seconds and return all triggered actions + resolved axes.
    pub fn step(&mut self, dt: f32) -> (Vec<ActionEvent>, BTreeMap<String, f32>) {
        self.sim_time_s += f64::from(dt.clamp(0.0, 0.25));
        let now_ns = self.now_ns();
        let mut events = Vec::new();
        let mut axes: BTreeMap<String, f32> = BTreeMap::new();

        // Collect active contexts from top of stack down until `blocks_lower`.
        let mut active_defs: Vec<InputContextDef> = Vec::new();
        for ctx_name in self.context_stack.iter().rev() {
            if let Some(def) = self.map.contexts.iter().find(|c| &c.name == ctx_name) {
                let blocks = def.blocks_lower;
                active_defs.push(def.clone());
                if blocks {
                    break;
                }
            }
        }

        // Pass 1: Evaluate Chords first so they can suppress single-button Hold triggers cleanly.
        for def in &active_defs {
            for b in &def.bindings {
                if let TriggerKind::Chord { secondary, window_sec } = b.trigger {
                    let t1 = self.timings.get(&b.source).cloned().unwrap_or_default();
                    let t2 = self.timings.get(&secondary).cloned().unwrap_or_default();
                    let both_down = t1.down && t2.down;
                    let just_formed = both_down && (!t1.prev_down || !t2.prev_down);
                    let within_window = (t1.press_time_s - t2.press_time_s).abs() <= f64::from(window_sec);
                    if just_formed && within_window {
                        if let Some(m1) = self.timings.get_mut(&b.source) {
                            m1.chord_suppressed = true;
                        }
                        if let Some(m2) = self.timings.get_mut(&secondary) {
                            m2.chord_suppressed = true;
                        }
                        let ev_ns = t1.last_event_ns.max(t2.last_event_ns);
                        let lat_us = self.record_latency(now_ns, ev_ns);
                        events.push(ActionEvent {
                            context: def.name.clone(),
                            action: b.action.clone(),
                            value: b.scale,
                            hold_progress: 1.0,
                            latency_us: lat_us,
                        });
                    }
                }
            }
        }

        // Pass 2: Evaluate all other bindings.
        for def in &active_defs {
            for b in &def.bindings {
                let val = self.raw_values.get(&b.source).copied().unwrap_or(0.0);
                let t = self.timings.get(&b.source).cloned().unwrap_or_default();

                match b.trigger {
                    TriggerKind::Down => {
                        if val.abs() > 1e-4 {
                            let entry = axes.entry(b.action.clone()).or_insert(0.0);
                            *entry = (*entry + val * b.scale).clamp(-1.0, 1.0);
                        }
                    }
                    TriggerKind::Pressed => {
                        if t.down && !t.prev_down {
                            let lat_us = self.record_latency(now_ns, t.last_event_ns);
                            events.push(ActionEvent {
                                context: def.name.clone(),
                                action: b.action.clone(),
                                value: b.scale,
                                hold_progress: 1.0,
                                latency_us: lat_us,
                            });
                        }
                    }
                    TriggerKind::Released => {
                        if !t.down && t.prev_down {
                            let lat_us = self.record_latency(now_ns, t.last_event_ns);
                            events.push(ActionEvent {
                                context: def.name.clone(),
                                action: b.action.clone(),
                                value: b.scale,
                                hold_progress: 0.0,
                                latency_us: lat_us,
                            });
                        }
                    }
                    TriggerKind::Tap { max_sec } => {
                        if !t.down && t.prev_down && !t.chord_suppressed {
                            let held = self.sim_time_s - t.press_time_s;
                            if held <= f64::from(max_sec) {
                                let lat_us = self.record_latency(now_ns, t.last_event_ns);
                                events.push(ActionEvent {
                                    context: def.name.clone(),
                                    action: b.action.clone(),
                                    value: b.scale,
                                    hold_progress: 1.0,
                                    latency_us: lat_us,
                                });
                            }
                        }
                    }
                    TriggerKind::Hold { duration_sec } => {
                        if t.down && !t.chord_suppressed {
                            let held = (self.sim_time_s - t.press_time_s) as f32;
                            let prog = (held / duration_sec.max(0.01)).clamp(0.0, 1.0);
                            if held >= duration_sec && !t.hold_fired {
                                if let Some(m) = self.timings.get_mut(&b.source) {
                                    m.hold_fired = true;
                                }
                                let lat_us = self.record_latency(now_ns, t.last_event_ns);
                                events.push(ActionEvent {
                                    context: def.name.clone(),
                                    action: b.action.clone(),
                                    value: b.scale,
                                    hold_progress: prog,
                                    latency_us: lat_us,
                                });
                            }
                        }
                    }
                    TriggerKind::DoubleTap { window_sec } => {
                        if t.down && !t.prev_down {
                            let since_prev = self.sim_time_s - t.last_tap_time_s;
                            if since_prev <= f64::from(window_sec) && since_prev > 0.0 {
                                let lat_us = self.record_latency(now_ns, t.last_event_ns);
                                events.push(ActionEvent {
                                    context: def.name.clone(),
                                    action: b.action.clone(),
                                    value: b.scale,
                                    hold_progress: 1.0,
                                    latency_us: lat_us,
                                });
                                if let Some(m) = self.timings.get_mut(&b.source) {
                                    m.last_tap_time_s = -10.0;
                                }
                            } else if let Some(m) = self.timings.get_mut(&b.source) {
                                m.last_tap_time_s = self.sim_time_s;
                            }
                        }
                    }
                    TriggerKind::HoldOrToggle { toggle } => {
                        if toggle {
                            if t.down && !t.prev_down {
                                let next_on = {
                                    let st = self.toggle_states.entry(b.action.clone()).or_insert(false);
                                    *st = !*st;
                                    *st
                                };
                                let lat_us = self.record_latency(now_ns, t.last_event_ns);
                                events.push(ActionEvent {
                                    context: def.name.clone(),
                                    action: b.action.clone(),
                                    value: if next_on { b.scale } else { 0.0 },
                                    hold_progress: if next_on { 1.0 } else { 0.0 },
                                    latency_us: lat_us,
                                });
                            }
                            if self.toggle_states.get(&b.action).copied().unwrap_or(false) {
                                axes.insert(b.action.clone(), b.scale);
                            }
                        } else if t.down {
                            axes.insert(b.action.clone(), b.scale);
                        }
                    }
                    TriggerKind::Chord { .. } => {}
                }
            }
        }

        // Snapshot prev_down for next frame.
        for t in self.timings.values_mut() {
            t.prev_down = t.down;
        }

        (events, axes)
    }

    fn record_latency(&mut self, now_ns: u64, event_ns: u64) -> f64 {
        if event_ns == 0 || now_ns < event_ns {
            return 0.0;
        }
        let us = (now_ns - event_ns) as f64 / 1000.0;
        if self.latency_samples_us.len() >= 2048 {
            self.latency_samples_us.pop_front();
        }
        self.latency_samples_us.push_back(us);
        us
    }

    /// Record end-to-end latency from OS/raw event timestamp to the moment the action's frame
    /// effect has been applied in the player loop.
    pub fn record_effect_latency_ns(&mut self, event_ns: u64, effect_ns: u64) -> f64 {
        if event_ns == 0 || effect_ns < event_ns {
            return 0.0;
        }
        let us = (effect_ns - event_ns) as f64 / 1000.0;
        if self.effect_latency_samples_us.len() >= 2048 {
            self.effect_latency_samples_us.pop_front();
        }
        self.effect_latency_samples_us.push_back(us);
        us
    }

    fn compute_stats(samples: &VecDeque<f64>) -> InputLatencyStats {
        if samples.is_empty() {
            return InputLatencyStats::default();
        }
        let mut sorted: Vec<f64> = samples.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let n = sorted.len();
        let mean = sorted.iter().sum::<f64>() / n as f64;
        InputLatencyStats {
            sample_count: n,
            p50_us: sorted[n / 2],
            p95_us: sorted[((n as f64 * 0.95) as usize).min(n - 1)],
            max_us: sorted[n - 1],
            mean_us: mean,
        }
    }

    pub fn latency_stats(&self) -> InputLatencyStats {
        Self::compute_stats(&self.latency_samples_us)
    }

    pub fn effect_latency_stats(&self) -> InputLatencyStats {
        Self::compute_stats(&self.effect_latency_samples_us)
    }

    /// Rebind an action in `context` for either KBM (`is_gamepad = false`) or Gamepad (`is_gamepad = true`).
    /// Detects conflicts in the same context; if `allow_swap` is true, swaps the conflicting action's binding.
    pub fn rebind(
        &mut self,
        context: &str,
        action: &str,
        is_gamepad: bool,
        new_source: InputSourceKind,
        allow_swap: bool,
    ) -> Result<RebindResult, String> {
        let ctx = self
            .map
            .contexts
            .iter_mut()
            .find(|c| c.name == context)
            .ok_or_else(|| format!("input context '{context}' not found"))?;

        let target_idx = ctx
            .bindings
            .iter()
            .position(|b| b.action == action && b.source.is_gamepad() == is_gamepad);

        let conflicts: Vec<RebindConflict> = ctx
            .bindings
            .iter()
            .filter(|b| b.action != action && b.source == new_source)
            .map(|b| RebindConflict {
                context: context.to_string(),
                action: b.action.clone(),
                source: b.source,
            })
            .collect();

        if !conflicts.is_empty() && !allow_swap {
            return Ok(RebindResult {
                applied: false,
                swapped_with: None,
                conflicts,
            });
        }

        let old_source = target_idx.map(|i| ctx.bindings[i].source);
        let mut swapped_with = None;
        if allow_swap && !conflicts.is_empty() {
            let conflict_action = conflicts[0].action.clone();
            if let Some(old_src) = old_source {
                if let Some(cb) = ctx
                    .bindings
                    .iter_mut()
                    .find(|b| b.action == conflict_action && b.source == new_source)
                {
                    cb.source = old_src;
                    swapped_with = Some(conflict_action);
                }
            }
        }

        if let Some(idx) = target_idx {
            ctx.bindings[idx].source = new_source;
        } else {
            ctx.bindings.push(ActionBindingDef {
                action: action.to_string(),
                source: new_source,
                trigger: TriggerKind::Pressed,
                scale: 1.0,
            });
        }

        // Persist override in settings.
        self.settings
            .overrides
            .retain(|o| !(o.context == context && o.action == action && o.is_gamepad == is_gamepad));
        self.settings.overrides.push(RebindOverride {
            context: context.to_string(),
            action: action.to_string(),
            is_gamepad,
            source: new_source,
        });

        Ok(RebindResult {
            applied: true,
            swapped_with,
            conflicts,
        })
    }

    pub fn apply_settings(&mut self, settings: InputSettingsFile) {
        self.settings = settings.clone();
        for ov in settings.overrides {
            let _ = self.rebind(&ov.context, &ov.action, ov.is_gamepad, ov.source, true);
        }
    }

    /// Resolve the prompt glyph for `action` based on current active device and live bindings.
    pub fn glyph_for_action(&self, context: &str, action: &str) -> InputGlyph {
        let want_gp = self.active_device != ActiveInputDevice::KeyboardMouse;
        let binding = self
            .map
            .contexts
            .iter()
            .find(|c| c.name == context)
            .and_then(|c| {
                c.bindings
                    .iter()
                    .find(|b| b.action == action && b.source.is_gamepad() == want_gp)
                    .or_else(|| c.bindings.iter().find(|b| b.action == action))
            });
        let (label, shape) = match binding.map(|b| b.source) {
            Some(src @ InputSourceKind::Key(_)) => {
                (src.display_label(self.active_device), "keycap".to_string())
            }
            Some(src @ InputSourceKind::MouseButton(_)) => {
                (src.display_label(self.active_device), "mouse".to_string())
            }
            Some(src @ InputSourceKind::GamepadButton(GamepadBtn::LB | GamepadBtn::RB)) => {
                (src.display_label(self.active_device), "bumper".to_string())
            }
            Some(src @ InputSourceKind::GamepadButton(_)) => (
                src.display_label(self.active_device),
                "circle_button".to_string(),
            ),
            Some(src @ InputSourceKind::GamepadAxis(_)) => {
                (src.display_label(self.active_device), "stick".to_string())
            }
            None => ("?".to_string(), "keycap".to_string()),
        };
        InputGlyph {
            action: action.to_string(),
            label,
            shape,
            device: self.active_device,
        }
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_hold_double_tap_and_chord_suppression_work() {
        // Build a dedicated test map covering Tap, Hold, DoubleTap, and Chord triggers
        // (kept out of the simple default engine map).
        let test_map = InputMapDoc {
            version: 1,
            contexts: vec![InputContextDef {
                name: "on_foot".to_string(),
                blocks_lower: false,
                bindings: vec![
                    ActionBindingDef { action: "tap_act".into(), source: InputSourceKind::Key(KeyCode::K), trigger: TriggerKind::Tap { max_sec: 0.22 }, scale: 1.0 },
                    ActionBindingDef { action: "hold_act".into(), source: InputSourceKind::Key(KeyCode::K), trigger: TriggerKind::Hold { duration_sec: 0.30 }, scale: 1.0 },
                    ActionBindingDef { action: "dtap_act".into(), source: InputSourceKind::Key(KeyCode::K), trigger: TriggerKind::DoubleTap { window_sec: 0.25 }, scale: 1.0 },
                    ActionBindingDef { action: "bumper_hold".into(), source: InputSourceKind::GamepadButton(GamepadBtn::LB), trigger: TriggerKind::Hold { duration_sec: 0.25 }, scale: 1.0 },
                    ActionBindingDef {
                        action: "bumper_chord".into(),
                        source: InputSourceKind::GamepadButton(GamepadBtn::LB),
                        trigger: TriggerKind::Chord {
                            secondary: InputSourceKind::GamepadButton(GamepadBtn::RB),
                            window_sec: 0.18,
                        },
                        scale: 1.0,
                    },
                ],
            }],
        };
        let mut inp = GameInputSystem::new(test_map);
        let t0 = inp.now_ns();

        // 1. Tap K (< 0.22s) triggers `tap_act`, not `hold_act`.
        inp.feed_event(RawInputEvent::Key { key: KeyCode::K, down: true, timestamp_ns: t0 });
        let (evs, _) = inp.step(0.05);
        assert!(evs.iter().all(|e| e.action != "hold_act"));
        inp.feed_event(RawInputEvent::Key { key: KeyCode::K, down: false, timestamp_ns: inp.now_ns() });
        let (evs, _) = inp.step(0.05);
        assert!(evs.iter().any(|e| e.action == "tap_act"), "short tap must fire tap_act");

        // 2. Second K press within 0.25s triggers `dtap_act` (DoubleTap).
        inp.feed_event(RawInputEvent::Key { key: KeyCode::K, down: true, timestamp_ns: inp.now_ns() });
        let (evs, _) = inp.step(0.05);
        assert!(evs.iter().any(|e| e.action == "dtap_act"), "double-tap K must fire dtap_act");

        // 3. Hold K for 0.35s triggers `hold_act` (Hold >= 0.30s).
        let _ = inp.step(0.20);
        let (evs, _) = inp.step(0.15);
        assert!(evs.iter().any(|e| e.action == "hold_act"), "holding K must fire hold_act");
        inp.feed_event(RawInputEvent::Key { key: KeyCode::K, down: false, timestamp_ns: inp.now_ns() });
        let _ = inp.step(0.05);

        // 4. Chord LB + RB within 0.18s fires `bumper_chord` and suppresses LB hold `bumper_hold`!
        let mut gp = GamepadState { connected: true, device_kind: ActiveInputDevice::GamepadXbox, ..Default::default() };
        gp.set_button(GamepadBtn::LB, true);
        inp.feed_event(RawInputEvent::Gamepad(gp, inp.now_ns()));
        let _ = inp.step(0.05);
        gp.set_button(GamepadBtn::RB, true);
        inp.feed_event(RawInputEvent::Gamepad(gp, inp.now_ns()));
        let (evs, _) = inp.step(0.05);
        assert!(evs.iter().any(|e| e.action == "bumper_chord"), "LB+RB must fire chord");
        // Keep holding for 0.3s -> single-bumper hold MUST remain suppressed!
        let (evs2, _) = inp.step(0.30);
        assert!(
            evs2.iter().all(|e| e.action != "bumper_hold"),
            "chord must suppress single-bumper hold"
        );
    }

    #[test]
    fn focus_lost_releases_all_held_keys_and_buttons() {
        let mut inp = GameInputSystem::default();
        inp.feed_event(RawInputEvent::Key { key: KeyCode::W, down: true, timestamp_ns: inp.now_ns() });
        let (_, axes_before) = inp.step(0.016);
        assert_eq!(axes_before.get("move_y").copied(), Some(1.0));

        inp.feed_event(RawInputEvent::FocusLost { timestamp_ns: inp.now_ns() });
        let (_, axes_after) = inp.step(0.016);
        assert!(
            axes_after.get("move_y").copied().unwrap_or(0.0).abs() < 1e-4,
            "FocusLost must release held movement keys"
        );
    }

    #[test]
    fn context_stack_blocks_lower_when_menu_is_open_and_mouse_look_inverts_y() {
        let mut inp = GameInputSystem::default();
        inp.settings.mouse_sensitivity = 2.0;
        inp.settings.ads_sensitivity_mult = 0.5;
        inp.settings.invert_y = true;
        inp.feed_event(RawInputEvent::MouseDelta { dx: 10.0, dy: 4.0, timestamp_ns: inp.now_ns() });
        let look = inp.consume_mouse_look(true);
        assert!((look[0] - 10.0).abs() < 1e-4);
        assert!((look[1] + 4.0).abs() < 1e-4, "invert_y must negate dy");

        // Push menu context (blocks_lower = true) -> W move_y in on_foot is blocked.
        inp.push_context("menu");
        inp.feed_event(RawInputEvent::Key { key: KeyCode::W, down: true, timestamp_ns: inp.now_ns() });
        let (_, axes) = inp.step(0.016);
        assert!(!axes.contains_key("move_y"), "menu context must block on_foot movement");

        // Pop menu -> on_foot resumes.
        inp.pop_context();
        let (_, axes2) = inp.step(0.016);
        assert_eq!(axes2.get("move_y").copied(), Some(1.0));
    }

    #[test]
    fn rebind_detects_conflicts_persists_atomically_and_updates_glyphs() {
        let mut inp = GameInputSystem::default();
        assert_eq!(inp.glyph_for_action("on_foot", "interact").label, "E");

        // Rebind interact to Space without allow_swap -> conflict with jump!
        let conflict = inp
            .rebind("on_foot", "interact", false, InputSourceKind::Key(KeyCode::Space), false)
            .unwrap();
        assert!(!conflict.applied);
        assert_eq!(conflict.conflicts[0].action, "jump");

        // Rebind interact to G (no conflict) + gamepad jump to LB (free in default map)
        let ok1 = inp
            .rebind("on_foot", "interact", false, InputSourceKind::Key(KeyCode::G), false)
            .unwrap();
        assert!(ok1.applied);
        let ok2 = inp
            .rebind("on_foot", "jump", true, InputSourceKind::GamepadButton(GamepadBtn::LB), false)
            .unwrap();
        assert!(ok2.applied);
        assert_eq!(inp.glyph_for_action("on_foot", "interact").label, "G");

        // Atomic save + reload into fresh GameInputSystem
        let tmp_path = std::env::temp_dir().join("aether_test_input_settings.json");
        inp.settings.save_atomic(&tmp_path).expect("save settings");
        let loaded = InputSettingsFile::load_from_path(&tmp_path).expect("load settings");
        let _ = std::fs::remove_file(&tmp_path);

        let mut fresh = GameInputSystem::default();
        fresh.apply_settings(loaded);
        assert_eq!(fresh.glyph_for_action("on_foot", "interact").label, "G");
        fresh.active_device = ActiveInputDevice::GamepadXbox;
        assert_eq!(fresh.glyph_for_action("on_foot", "jump").label, "LB");
    }

    #[test]
    fn generic_hid_gamepad_report_parses_sticks_hat_and_buttons() {
        // Report ID 0x01, LX=255 (+1), LY=0 (+1), RX=128 (0), RY=128 (0), b0=0x22 (South + DpadEast), b1=0x03 (LB+RB), LT=255, RT=128
        let report = [0x01u8, 255, 0, 128, 128, 0x22, 0x03, 0, 255, 128];
        let gp = parse_generic_hid_gamepad_report(&report, true).expect("parse HID report");
        assert_eq!(gp.device_kind, ActiveInputDevice::GamepadPlayStation);
        assert!(gp.left_stick[0] > 0.95);
        assert!(gp.left_stick[1] > 0.95);
        assert!(gp.is_button_down(GamepadBtn::South));
        assert!(gp.is_button_down(GamepadBtn::DpadRight));
        assert!(gp.is_button_down(GamepadBtn::LB));
        assert!(gp.is_button_down(GamepadBtn::RB));
        assert!(gp.left_trigger > 0.99);
    }
}
