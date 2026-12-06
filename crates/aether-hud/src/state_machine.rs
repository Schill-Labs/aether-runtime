//! Data-driven widget state machines with deterministic transitions and tween hooks.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::binding::{CompareOp, DataStore};
use crate::tween::{Easing, LoopMode, TweenEngine, TweenProperty, TweenTrack};

/// Discrete visual/interactive state of a widget.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetState {
    /// Default resting state.
    #[default]
    Normal,
    /// Pointer hovering over widget.
    Hovered,
    /// Gamepad/keyboard focus active on widget.
    Focused,
    /// Actively pressed/held.
    Pressed,
    /// Interaction disabled.
    Disabled,
    /// Toggled on or active selection.
    Selected,
    /// Critical warning/alert state (e.g. low health, low ammo, overheated).
    Alert,
    /// Game-specific custom state name.
    Custom(String),
}

/// Condition that triggers a transition in a [`StateMachineDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "trigger", rename_all = "snake_case")]
pub enum StateTrigger {
    /// Trigger when numeric `path <op> value` holds in [`DataStore`].
    DataThreshold {
        /// Key path in [`DataStore`].
        path: String,
        /// Comparison operator.
        op: CompareOp,
        /// Threshold scalar.
        value: f64,
    },
    /// Trigger when normalized ratio `path / max_path <op> ratio` holds in [`DataStore`].
    DataRatioThreshold {
        /// Numerator path in [`DataStore`].
        path: String,
        /// Denominator path in [`DataStore`].
        max_path: String,
        /// Comparison operator.
        op: CompareOp,
        /// Threshold ratio in `[0, 1]`.
        ratio: f64,
    },
    /// Trigger when boolean path equals `expected`.
    DataBool {
        /// Key path in [`DataStore`].
        path: String,
        /// Expected boolean value.
        expected: bool,
    },
    /// Trigger when widget receives gamepad/keyboard focus.
    OnFocus,
    /// Trigger when widget loses focus.
    OnBlur,
    /// Trigger when pointer enters widget.
    OnHover,
    /// Trigger when pointer leaves widget.
    OnUnhover,
    /// Trigger when widget is pressed.
    OnPress,
    /// Trigger when widget press releases.
    OnRelease,
}

impl StateTrigger {
    /// Evaluate data-driven triggers against `store` (`None` for interaction-only triggers).
    pub fn eval_data(&self, store: &DataStore) -> Option<bool> {
        match self {
            Self::DataThreshold { path, op, value } => {
                let v = store.get_f64(path)?;
                Some(op.eval(v, *value))
            }
            Self::DataRatioThreshold {
                path,
                max_path,
                op,
                ratio,
            } => {
                let cur = store.get_f64(path)?;
                let max_v = store.get_f64(max_path)?;
                let r = if max_v.abs() <= 1e-9 {
                    0.0
                } else {
                    cur / max_v
                };
                Some(op.eval(r, *ratio))
            }
            Self::DataBool { path, expected } => Some(store.get_bool(path)? == *expected),
            _ => None,
        }
    }
}

/// Optional tween spawned automatically when entering a state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateTransitionTween {
    /// Animated property.
    pub property: TweenProperty,
    /// Starting value.
    pub from: f32,
    /// Target value.
    pub to: f32,
    /// Duration in seconds.
    pub duration_s: f32,
    /// Easing curve.
    #[serde(default)]
    pub easing: Easing,
    /// Repeat mode (use `PingPong` for low-health pulse).
    #[serde(default)]
    pub loop_mode: LoopMode,
}

/// One transition edge inside a [`StateMachineDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateTransition {
    /// Required source state (`None` = match from any state except `to`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<WidgetState>,
    /// Target state to enter when `condition` fires.
    pub to: WidgetState,
    /// Trigger condition.
    pub condition: StateTrigger,
    /// Optional tween(s) triggered on entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tweens: Vec<StateTransitionTween>,
}

/// Declarative per-widget state machine definition serialized inside a HUD document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateMachineDef {
    /// Initial state when the HUD boots.
    #[serde(default)]
    pub initial: WidgetState,
    /// Ordered transition rules (first matching rule wins deterministically).
    #[serde(default)]
    pub transitions: Vec<StateTransition>,
}

/// Runtime tracker mapping `widget_id -> WidgetState`.
#[derive(Clone, Debug, Default)]
pub struct WidgetStateMap {
    states: BTreeMap<String, WidgetState>,
}

impl WidgetStateMap {
    /// Get current state for `widget_id` (defaults to [`WidgetState::Normal`]).
    pub fn get(&self, widget_id: &str) -> WidgetState {
        self.states
            .get(widget_id)
            .cloned()
            .unwrap_or(WidgetState::Normal)
    }

    /// Force-set state for `widget_id`, returning true if it changed.
    pub fn set(&mut self, widget_id: impl Into<String>, state: WidgetState) -> bool {
        let id = widget_id.into();
        if self.states.get(&id) == Some(&state) {
            return false;
        }
        self.states.insert(id, state);
        true
    }

    /// Evaluate data-driven rules for `widget_id` and spawn transition tweens on change.
    pub fn evaluate_data_machine(
        &mut self,
        widget_id: &str,
        machine: &StateMachineDef,
        store: &DataStore,
        tweens: &mut TweenEngine,
    ) -> Option<WidgetState> {
        let current = self
            .states
            .entry(widget_id.to_string())
            .or_insert_with(|| machine.initial.clone())
            .clone();

        for tr in &machine.transitions {
            if tr.to == current {
                continue;
            }
            if let Some(req_from) = &tr.from {
                if *req_from != current {
                    continue;
                }
            }
            if tr.condition.eval_data(store) == Some(true) {
                self.states.insert(widget_id.to_string(), tr.to.clone());
                spawn_transition_tweens(widget_id, &tr.tweens, tweens);
                return Some(tr.to.clone());
            }
        }
        None
    }

    /// Fire an interaction trigger (focus/hover/press) against `machine`, or fall back to standard
    /// button/control state transitions if no custom rule matches.
    pub fn apply_interaction_trigger(
        &mut self,
        widget_id: &str,
        trigger: &StateTrigger,
        machine: Option<&StateMachineDef>,
        enabled: bool,
        tweens: &mut TweenEngine,
    ) -> WidgetState {
        if !enabled {
            self.set(widget_id, WidgetState::Disabled);
            return WidgetState::Disabled;
        }
        let current = self.get(widget_id);
        if let Some(def) = machine {
            for tr in &def.transitions {
                if &tr.condition != trigger {
                    continue;
                }
                if let Some(req_from) = &tr.from {
                    if *req_from != current {
                        continue;
                    }
                }
                if tr.to != current {
                    self.states.insert(widget_id.to_string(), tr.to.clone());
                    spawn_transition_tweens(widget_id, &tr.tweens, tweens);
                    return tr.to.clone();
                }
            }
        }

        let next = match trigger {
            StateTrigger::OnFocus => WidgetState::Focused,
            StateTrigger::OnBlur => WidgetState::Normal,
            StateTrigger::OnHover => {
                if current == WidgetState::Pressed {
                    WidgetState::Pressed
                } else {
                    WidgetState::Hovered
                }
            }
            StateTrigger::OnUnhover => {
                if current == WidgetState::Focused {
                    WidgetState::Focused
                } else {
                    WidgetState::Normal
                }
            }
            StateTrigger::OnPress => WidgetState::Pressed,
            StateTrigger::OnRelease => WidgetState::Focused,
            _ => current,
        };
        self.states.insert(widget_id.to_string(), next.clone());
        next
    }
}

fn spawn_transition_tweens(
    widget_id: &str,
    specs: &[StateTransitionTween],
    tweens: &mut TweenEngine,
) {
    for spec in specs {
        let mut track = TweenTrack::new(
            widget_id,
            spec.property,
            spec.from,
            spec.to,
            spec.duration_s,
            spec.easing,
        );
        track.loop_mode = spec.loop_mode;
        tweens.play(track);
    }
}
