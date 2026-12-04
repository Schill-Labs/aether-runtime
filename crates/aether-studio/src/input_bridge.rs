use crate::ui::UiInputState;
use aether_core::scene::InputSystem;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Snapshot of a physical or synthetic Xbox/XInput gamepad state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GamepadSnapshot {
    pub connected: bool,
    pub controller_index: u32,
    pub left_stick: [f32; 2],
    pub right_stick: [f32; 2],
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub y: bool,
    pub lb: bool,
    pub rb: bool,
    pub start: bool,
    pub back: bool,
    pub dpad: [i8; 2],
}

/// Deterministic synthetic input state for automated PIE and UI integration tests.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyntheticInputOverride {
    pub pressed_keys: BTreeSet<u32>,
    pub just_pressed_keys: BTreeSet<u32>,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub gamepad: Option<GamepadSnapshot>,
}

/// Unified Win32 keyboard/mouse + XInput gamepad + synthetic test input poller.
#[derive(Clone, Debug, Default)]
pub struct InputBridge {
    pub override_state: Option<SyntheticInputOverride>,
    pub last_gamepad: GamepadSnapshot,
}

impl InputBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_synthetic_override(&mut self, ov: Option<SyntheticInputOverride>) {
        self.override_state = ov;
    }

    pub fn clear_override(&mut self) {
        self.override_state = None;
    }

    /// Poll all 4 XInput slots safely (`ERROR_DEVICE_NOT_CONNECTED` returns `None`, never panics).
    pub fn poll_all_xinput_slots() -> [Option<GamepadSnapshot>; 4] {
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::XboxController::{
                XInputGetState, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
                XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
                XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER,
                XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X,
                XINPUT_GAMEPAD_Y, XINPUT_STATE, XUSER_MAX_COUNT,
            };

            let mut input_sys = InputSystem::default();
            input_sys.deadzone = 0.24;
            let mut slots: [Option<GamepadSnapshot>; 4] = [None, None, None, None];
            for idx in 0..XUSER_MAX_COUNT.min(4) {
                let mut state = XINPUT_STATE::default();
                let res = unsafe { XInputGetState(idx, &mut state) };
                if res == 0 {
                    let gp = state.Gamepad;
                    let lx = normalize_i16_axis(gp.sThumbLX);
                    let ly = normalize_i16_axis(gp.sThumbLY);
                    let rx = normalize_i16_axis(gp.sThumbRX);
                    let ry = normalize_i16_axis(gp.sThumbRY);
                    let ls = input_sys.apply_radial_deadzone(Vec2::new(lx, ly));
                    let rs = input_sys.apply_radial_deadzone(Vec2::new(rx, ry));
                    let btns = gp.wButtons.0;
                    let dpad_x = if (btns & XINPUT_GAMEPAD_DPAD_RIGHT.0) != 0 {
                        1
                    } else if (btns & XINPUT_GAMEPAD_DPAD_LEFT.0) != 0 {
                        -1
                    } else {
                        0
                    };
                    let dpad_y = if (btns & XINPUT_GAMEPAD_DPAD_UP.0) != 0 {
                        1
                    } else if (btns & XINPUT_GAMEPAD_DPAD_DOWN.0) != 0 {
                        -1
                    } else {
                        0
                    };
                    slots[idx as usize] = Some(GamepadSnapshot {
                        connected: true,
                        controller_index: idx,
                        left_stick: [ls.x, ls.y],
                        right_stick: [rs.x, rs.y],
                        left_trigger: f32::from(gp.bLeftTrigger) / 255.0,
                        right_trigger: f32::from(gp.bRightTrigger) / 255.0,
                        a: (btns & XINPUT_GAMEPAD_A.0) != 0,
                        b: (btns & XINPUT_GAMEPAD_B.0) != 0,
                        x: (btns & XINPUT_GAMEPAD_X.0) != 0,
                        y: (btns & XINPUT_GAMEPAD_Y.0) != 0,
                        lb: (btns & XINPUT_GAMEPAD_LEFT_SHOULDER.0) != 0,
                        rb: (btns & XINPUT_GAMEPAD_RIGHT_SHOULDER.0) != 0,
                        start: (btns & XINPUT_GAMEPAD_START.0) != 0,
                        back: (btns & XINPUT_GAMEPAD_BACK.0) != 0,
                        dpad: [dpad_x, dpad_y],
                    });
                }
            }
            slots
        }
        #[cfg(not(windows))]
        {
            [None, None, None, None]
        }
    }

    /// Return the first connected XInput gamepad snapshot, or disconnected default.
    pub fn poll_gamepad(&mut self) -> GamepadSnapshot {
        if let Some(ov) = &self.override_state {
            if let Some(mut gp) = ov.gamepad {
                let sanitize_axis = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
                let sanitize_trig = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
                let mut input_sys = InputSystem::default();
                input_sys.deadzone = 0.24;
                let ls = input_sys.apply_radial_deadzone(Vec2::new(
                    sanitize_axis(gp.left_stick[0]),
                    sanitize_axis(gp.left_stick[1]),
                ));
                let rs = input_sys.apply_radial_deadzone(Vec2::new(
                    sanitize_axis(gp.right_stick[0]),
                    sanitize_axis(gp.right_stick[1]),
                ));
                gp.left_stick = [sanitize_axis(ls.x), sanitize_axis(ls.y)];
                gp.right_stick = [sanitize_axis(rs.x), sanitize_axis(rs.y)];
                gp.left_trigger = sanitize_trig(gp.left_trigger);
                gp.right_trigger = sanitize_trig(gp.right_trigger);
                self.last_gamepad = gp;
                return gp;
            }
        }
        let slots = Self::poll_all_xinput_slots();
        let snap = slots.into_iter().flatten().next().unwrap_or_default();
        self.last_gamepad = snap;
        snap
    }

    /// Merge live `UiInputState` with any synthetic test override and polled gamepad state.
    pub fn effective_ui_input(&mut self, base: &UiInputState) -> (UiInputState, GamepadSnapshot) {
        let gamepad = self.poll_gamepad();
        let sanitize_f = |v: f32| if v.is_finite() { v } else { 0.0 };
        let mut merged = base.clone();
        merged.mouse_x = sanitize_f(merged.mouse_x);
        merged.mouse_y = sanitize_f(merged.mouse_y);
        merged.mouse_dx = sanitize_f(merged.mouse_dx);
        merged.mouse_dy = sanitize_f(merged.mouse_dy);
        if let Some(ov) = &self.override_state {
            merged.pressed_keys.extend(ov.pressed_keys.iter().copied());
            merged
                .just_pressed_keys
                .extend(ov.just_pressed_keys.iter().copied());
            merged.mouse_dx += sanitize_f(ov.mouse_dx);
            merged.mouse_dy += sanitize_f(ov.mouse_dy);
        }
        (merged, gamepad)
    }
}

#[cfg(windows)]
fn normalize_i16_axis(v: i16) -> f32 {
    if v >= 0 {
        f32::from(v) / 32767.0
    } else {
        f32::from(v) / 32768.0
    }
}
