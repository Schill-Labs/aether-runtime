//! Gamepad directional focus navigation graph, input mapping hooks, and UI interaction events.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::types::Rect;

/// Cardinal gamepad / keyboard focus navigation direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusDirection {
    /// Navigate upward (`-Y`).
    Up,
    /// Navigate downward (`+Y`).
    Down,
    /// Navigate left (`-X`).
    Left,
    /// Navigate right (`+X`).
    Right,
}

/// Optional explicit neighbor links overriding spatial auto-navigation (Godot/O3DE/UMG pattern).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavLinks {
    /// Explicit widget id when pressing Up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<String>,
    /// Explicit widget id when pressing Down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<String>,
    /// Explicit widget id when pressing Left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// Explicit widget id when pressing Right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<String>,
    /// Allow wrapping from last element back to opposite edge when no spatial neighbor exists.
    #[serde(default)]
    pub wrap: bool,
}

impl NavLinks {
    /// Return explicit neighbor for `dir`, if configured.
    pub fn target(&self, dir: FocusDirection) -> Option<&str> {
        match dir {
            FocusDirection::Up => self.up.as_deref(),
            FocusDirection::Down => self.down.as_deref(),
            FocusDirection::Left => self.left.as_deref(),
            FocusDirection::Right => self.right.as_deref(),
        }
    }

    /// Iterate all explicitly declared `(direction, target_id)` pairs.
    pub fn explicit_targets(&self) -> Vec<(FocusDirection, &str)> {
        let mut out = Vec::new();
        if let Some(t) = self.up.as_deref() {
            out.push((FocusDirection::Up, t));
        }
        if let Some(t) = self.down.as_deref() {
            out.push((FocusDirection::Down, t));
        }
        if let Some(t) = self.left.as_deref() {
            out.push((FocusDirection::Left, t));
        }
        if let Some(t) = self.right.as_deref() {
            out.push((FocusDirection::Right, t));
        }
        out
    }
}

/// One focusable entry in a built [`FocusGraph`].
#[derive(Clone, Debug, PartialEq)]
pub struct FocusNode {
    /// Widget id.
    pub id: String,
    /// Computed logical layout rectangle.
    pub rect: Rect,
    /// Explicit navigation overrides.
    pub links: NavLinks,
    /// Optional focus scope group (e.g. `"pause_modal"`, `"inventory"`).
    pub scope: Option<String>,
    /// True if eligible for focus right now (visible and enabled).
    pub focusable: bool,
}

/// Directional focus navigation graph built from computed widget layout rects.
///
/// Follows AAA console navigation rules (Unreal CommonUI / O3DE LyShine / W3C Spatial Navigation):
/// 1. Explicit `NavLinks` take precedence when targeting a focusable node in the active scope.
/// 2. Otherwise, automatic spatial search picks the best candidate in the directional half-plane,
///    favoring candidates whose perpendicular span overlaps the source rect, with deterministic
///    tie-breaking by `id`.
/// 3. If `wrap` is enabled on the source node and no candidate lies ahead, wraps to the farthest
///    aligned node on the opposite side.
#[derive(Clone, Debug, Default)]
pub struct FocusGraph {
    nodes: BTreeMap<String, FocusNode>,
    order: Vec<String>,
}

impl FocusGraph {
    /// Construct a focus graph from laid-out focusable nodes.
    pub fn build(nodes: Vec<FocusNode>) -> Self {
        let mut map = BTreeMap::new();
        let mut order = Vec::with_capacity(nodes.len());
        for node in nodes {
            if node.focusable {
                order.push(node.id.clone());
                map.insert(node.id.clone(), node);
            }
        }
        Self { nodes: map, order }
    }

    /// True if `id` is a currently focusable node in this graph.
    pub fn contains(&self, id: &str) -> bool {
        self.nodes.contains_key(id)
    }

    /// Number of focusable nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// First focusable node id (optionally restricted to `active_scope`), used as default focus root.
    pub fn first_focusable(&self, active_scope: Option<&str>) -> Option<&str> {
        self.order
            .iter()
            .find(|id| {
                self.nodes
                    .get(*id)
                    .is_some_and(|n| scope_matches(n.scope.as_deref(), active_scope))
            })
            .map(String::as_str)
    }

    /// Compute the next focused widget id when moving from `from_id` in `dir`.
    pub fn navigate(
        &self,
        from_id: &str,
        dir: FocusDirection,
        active_scope: Option<&str>,
    ) -> Option<String> {
        let src = self.nodes.get(from_id)?;
        if !scope_matches(src.scope.as_deref(), active_scope) {
            return self.first_focusable(active_scope).map(str::to_string);
        }

        // 1. Explicit neighbor override.
        if let Some(target_id) = src.links.target(dir) {
            if let Some(target) = self.nodes.get(target_id) {
                if scope_matches(target.scope.as_deref(), active_scope) {
                    return Some(target.id.clone());
                }
            }
        }

        // 2. Spatial directional cone scoring.
        let mut best: Option<(f32, &str)> = None;
        for cand in self.nodes.values() {
            if cand.id == src.id || !scope_matches(cand.scope.as_deref(), active_scope) {
                continue;
            }
            if let Some(score) = directional_score(src.rect, cand.rect, dir) {
                let replace = match best {
                    None => true,
                    Some((best_score, best_id)) => {
                        score < best_score - 1e-4
                            || ((score - best_score).abs() <= 1e-4 && cand.id.as_str() < best_id)
                    }
                };
                if replace {
                    best = Some((score, cand.id.as_str()));
                }
            }
        }
        if let Some((_, id)) = best {
            return Some(id.to_string());
        }

        // 3. Optional wrap-around to farthest opposite candidate along same axis.
        if src.links.wrap {
            let opposite = match dir {
                FocusDirection::Up => FocusDirection::Down,
                FocusDirection::Down => FocusDirection::Up,
                FocusDirection::Left => FocusDirection::Right,
                FocusDirection::Right => FocusDirection::Left,
            };
            let mut farthest: Option<(f32, &str)> = None;
            for cand in self.nodes.values() {
                if cand.id == src.id || !scope_matches(cand.scope.as_deref(), active_scope) {
                    continue;
                }
                let [sx, sy] = src.rect.center();
                let [cx, cy] = cand.rect.center();
                let (primary, perp) = match opposite {
                    FocusDirection::Up => (sy - cy, (cx - sx).abs()),
                    FocusDirection::Down => (cy - sy, (cx - sx).abs()),
                    FocusDirection::Left => (sx - cx, (cy - sy).abs()),
                    FocusDirection::Right => (cx - sx, (cy - sy).abs()),
                };
                if primary <= 1e-3 {
                    continue;
                }
                // Maximize primary distance while strongly penalizing perpendicular drift.
                let rank = primary - perp * 2.5;
                let replace = match farthest {
                    None => true,
                    Some((best_rank, best_id)) => {
                        rank > best_rank + 1e-4
                            || ((rank - best_rank).abs() <= 1e-4 && cand.id.as_str() < best_id)
                    }
                };
                if replace {
                    farthest = Some((rank, cand.id.as_str()));
                }
            }
            if let Some((_, id)) = farthest {
                return Some(id.to_string());
            }
        }

        None
    }

    /// Breadth-first reachability set from `root_id` across all 4 cardinal directions.
    /// Used by the validator to detect unreachable focusable islands (`AE-HUD-0402`).
    pub fn reachable_from(&self, root_id: &str, active_scope: Option<&str>) -> BTreeSet<String> {
        let mut visited = BTreeSet::new();
        if !self.contains(root_id) {
            return visited;
        }
        let mut queue = VecDeque::new();
        visited.insert(root_id.to_string());
        queue.push_back(root_id.to_string());

        let dirs = [
            FocusDirection::Up,
            FocusDirection::Down,
            FocusDirection::Left,
            FocusDirection::Right,
        ];
        while let Some(cur) = queue.pop_front() {
            for dir in dirs {
                if let Some(next) = self.navigate(&cur, dir, active_scope) {
                    if visited.insert(next.clone()) {
                        queue.push_back(next);
                    }
                }
            }
        }
        visited
    }
}

fn scope_matches(node_scope: Option<&str>, active_scope: Option<&str>) -> bool {
    match active_scope {
        None => true,
        Some(active) => node_scope == Some(active),
    }
}

/// Score a directional move from `src` to `dst` in `dir`; lower is better, `None` if outside half-plane.
fn directional_score(src: Rect, dst: Rect, dir: FocusDirection) -> Option<f32> {
    let [sx, sy] = src.center();
    let [dx, dy] = dst.center();

    let (primary_delta, edge_gap, perp_delta, perp_overlap) = match dir {
        FocusDirection::Up => {
            let primary = sy - dy;
            let gap = (src.y - dst.bottom()).max(0.0);
            let perp = (dx - sx).abs();
            let overlap = (src.right().min(dst.right()) - src.x.max(dst.x)).max(0.0);
            (primary, gap, perp, overlap)
        }
        FocusDirection::Down => {
            let primary = dy - sy;
            let gap = (dst.y - src.bottom()).max(0.0);
            let perp = (dx - sx).abs();
            let overlap = (src.right().min(dst.right()) - src.x.max(dst.x)).max(0.0);
            (primary, gap, perp, overlap)
        }
        FocusDirection::Left => {
            let primary = sx - dx;
            let gap = (src.x - dst.right()).max(0.0);
            let perp = (dy - sy).abs();
            let overlap = (src.bottom().min(dst.bottom()) - src.y.max(dst.y)).max(0.0);
            (primary, gap, perp, overlap)
        }
        FocusDirection::Right => {
            let primary = dx - sx;
            let gap = (dst.x - src.right()).max(0.0);
            let perp = (dy - sy).abs();
            let overlap = (src.bottom().min(dst.bottom()) - src.y.max(dst.y)).max(0.0);
            (primary, gap, perp, overlap)
        }
    };

    if primary_delta <= 1e-3 {
        return None;
    }

    // Strongly favor aligned candidates whose perpendicular span overlaps the source widget
    // (prevents diagonal jumps over directly adjacent neighbors in grids and stacks).
    let perp_weight = if perp_overlap > 0.0 { 0.8 } else { 3.5 };
    Some(edge_gap + primary_delta * 0.25 + perp_delta * perp_weight)
}

/// Active input device family (controls button prompt glyph rendering on abilities/buttons).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum InputDeviceKind {
    /// Keyboard + mouse prompts (`[E]`, `[SPACE]`, `[Q]`).
    #[default]
    KeyboardMouse,
    /// Xbox controller prompts (`(A)`, `(B)`, `(LB)`, `(RB)`).
    GamepadXbox,
    /// PlayStation DualSense prompts (`(Cross)`, `(Circle)`, `(L1)`, `(R1)`).
    GamepadPlayStation,
    /// Nintendo Switch prompts (`(B)`, `(A)`, `(L)`, `(R)`).
    GamepadSwitch,
    /// Touch screen (hides key prompts or shows tap hint).
    Touch,
}

/// Abstract UI navigation and interaction action (CommonUI / Enhanced Input pattern).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAction {
    /// Focus up / list previous.
    NavigateUp,
    /// Focus down / list next.
    NavigateDown,
    /// Focus left / decrement slider.
    NavigateLeft,
    /// Focus right / increment slider.
    NavigateRight,
    /// Activate focused control (Enter / Gamepad South).
    Confirm,
    /// Close modal / cancel radial (Esc / Gamepad East).
    Cancel,
    /// Previous tab / category (LB / Q).
    PagePrev,
    /// Next tab / category (RB / E).
    PageNext,
    /// Toggle or hold radial wheel open.
    RadialToggle,
    /// Game-specific custom HUD action id.
    Custom(String),
}

/// Maps hardware input tokens and per-device prompt strings to [`UiAction`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputBindingMap {
    /// Raw input token (e.g. `"Gamepad.DPadUp"`, `"Keyboard.Enter"`) -> abstract [`UiAction`].
    pub bindings: BTreeMap<String, UiAction>,
    /// Per-device prompt label for each action name (e.g. `"ability_1"` -> `(Xbox: "LB", KBM: "1")`).
    pub prompts: BTreeMap<String, BTreeMap<InputDeviceKind, String>>,
}

impl Default for InputBindingMap {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for (raw, act) in [
            ("Keyboard.Up", UiAction::NavigateUp),
            ("Keyboard.W", UiAction::NavigateUp),
            ("Gamepad.DPadUp", UiAction::NavigateUp),
            ("Keyboard.Down", UiAction::NavigateDown),
            ("Keyboard.S", UiAction::NavigateDown),
            ("Gamepad.DPadDown", UiAction::NavigateDown),
            ("Keyboard.Left", UiAction::NavigateLeft),
            ("Keyboard.A", UiAction::NavigateLeft),
            ("Gamepad.DPadLeft", UiAction::NavigateLeft),
            ("Keyboard.Right", UiAction::NavigateRight),
            ("Keyboard.D", UiAction::NavigateRight),
            ("Gamepad.DPadRight", UiAction::NavigateRight),
            ("Keyboard.Enter", UiAction::Confirm),
            ("Keyboard.Space", UiAction::Confirm),
            ("Gamepad.FaceSouth", UiAction::Confirm),
            ("Keyboard.Escape", UiAction::Cancel),
            ("Gamepad.FaceEast", UiAction::Cancel),
            ("Keyboard.Q", UiAction::PagePrev),
            ("Gamepad.LeftShoulder", UiAction::PagePrev),
            ("Keyboard.E", UiAction::PageNext),
            ("Gamepad.RightShoulder", UiAction::PageNext),
            ("Keyboard.Tab", UiAction::RadialToggle),
            ("Gamepad.LeftBumper", UiAction::RadialToggle),
        ] {
            bindings.insert(raw.to_string(), act);
        }

        let mut prompts = BTreeMap::new();
        let mut confirm = BTreeMap::new();
        confirm.insert(InputDeviceKind::KeyboardMouse, "ENTER".to_string());
        confirm.insert(InputDeviceKind::GamepadXbox, "A".to_string());
        confirm.insert(InputDeviceKind::GamepadPlayStation, "Cross".to_string());
        confirm.insert(InputDeviceKind::GamepadSwitch, "B".to_string());
        prompts.insert("confirm".to_string(), confirm);

        let mut cancel = BTreeMap::new();
        cancel.insert(InputDeviceKind::KeyboardMouse, "ESC".to_string());
        cancel.insert(InputDeviceKind::GamepadXbox, "B".to_string());
        cancel.insert(InputDeviceKind::GamepadPlayStation, "Circle".to_string());
        cancel.insert(InputDeviceKind::GamepadSwitch, "A".to_string());
        prompts.insert("cancel".to_string(), cancel);

        Self { bindings, prompts }
    }
}

impl InputBindingMap {
    /// Resolve a raw device token into an abstract [`UiAction`].
    pub fn resolve_raw(&self, token: &str) -> Option<UiAction> {
        self.bindings.get(token).cloned()
    }

    /// Look up the display prompt for `action_key` on `device`, falling back to `KeyboardMouse`
    /// or the raw `action_key`.
    pub fn prompt_for<'a>(&'a self, action_key: &'a str, device: InputDeviceKind) -> &'a str {
        if let Some(by_dev) = self.prompts.get(action_key) {
            if let Some(p) = by_dev.get(&device) {
                return p.as_str();
            }
            if let Some(p) = by_dev.get(&InputDeviceKind::KeyboardMouse) {
                return p.as_str();
            }
        }
        action_key
    }
}

/// Input event fed into [`crate::runtime::HudRuntime::handle_input`].
#[derive(Clone, Debug, PartialEq)]
pub enum UiInputEvent {
    /// Abstract UI action pressed.
    ActionPressed(UiAction),
    /// Abstract UI action released.
    ActionReleased(UiAction),
    /// Raw hardware input token resolved through [`InputBindingMap`].
    RawPressed(String),
    /// Pointer moved to logical coordinates `[x, y]`.
    PointerMove([f32; 2]),
    /// Primary pointer button pressed at logical coordinates `[x, y]`.
    PointerDown([f32; 2]),
    /// Primary pointer button released at logical coordinates `[x, y]`.
    PointerUp([f32; 2]),
    /// Analog thumbstick direction vector `[-1..1, -1..1]` (used by radial menus).
    StickAxis {
        /// Horizontal axis (`+X` right).
        x: f32,
        /// Vertical axis (`+Y` down in UI screen space).
        y: f32,
    },
}

/// High-level gameplay/UI event emitted by [`crate::runtime::HudRuntime`] for the host game to react to.
#[derive(Clone, Debug, PartialEq)]
pub enum HudEvent {
    /// Focus moved from `previous` to `current`.
    FocusChanged {
        /// Previously focused widget id.
        previous: Option<String>,
        /// Newly focused widget id.
        current: Option<String>,
    },
    /// Button was confirmed/clicked.
    ButtonActivated {
        /// Widget id.
        widget_id: String,
        /// Configured action id.
        action_id: String,
    },
    /// Toggle flipped its bound boolean value.
    ToggleChanged {
        /// Widget id.
        widget_id: String,
        /// Bound data path (if any).
        binding: Option<String>,
        /// New boolean value.
        checked: bool,
    },
    /// Slider adjusted its bound numeric value.
    SliderChanged {
        /// Widget id.
        widget_id: String,
        /// Bound data path (if any).
        binding: Option<String>,
        /// New clamped value.
        value: f32,
    },
    /// Inventory slot activated.
    InventorySlotActivated {
        /// Inventory widget id.
        widget_id: String,
        /// Selected column (`0..cols`).
        col: u32,
        /// Selected row (`0..rows`).
        row: u32,
        /// Item id in slot (if non-empty).
        item_id: Option<String>,
    },
    /// Radial menu wedge confirmed.
    RadialSelected {
        /// Radial widget id.
        widget_id: String,
        /// Selected wedge index.
        slice_index: usize,
        /// Wedge action id.
        action_id: String,
    },
    /// Dialog branching choice selected.
    DialogChoiceSelected {
        /// Dialog widget id.
        widget_id: String,
        /// Choice index.
        choice_index: usize,
        /// Choice id.
        choice_id: String,
    },
}
