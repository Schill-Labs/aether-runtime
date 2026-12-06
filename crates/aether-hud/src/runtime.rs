//! Stateful deterministic HUD runtime: fixed-dt stepping, interaction routing, and DrawList emission.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::binding::DataStore;
use crate::document::HudDocument;
use crate::draw_list::{DrawCommand, DrawList};
use crate::interaction::{
    FocusDirection, FocusGraph, FocusNode, HudEvent, InputBindingMap, InputDeviceKind, UiAction,
    UiInputEvent,
};
use crate::layout::{
    compute_layout, resolve_key_or_literal, resolve_label_text, ComputedNode, LayoutContext,
    LayoutResult,
};
use crate::nine_slice::compute_nine_slice_patches;
use crate::state_machine::{StateTrigger, WidgetState, WidgetStateMap};
use crate::text::{detect_text_direction, format_template, LocTable, TextMeasurer};
use crate::theme::ResolvedStyle;
use crate::tween::{Easing, TweenEngine, TweenProperty};
use crate::types::{Color, FontSpec, FontWeight, Rect, TextAlign, TextDirection, Viewport};
use crate::widgets::{
    BarFillDirection, CrosshairStyle, DamageNumber, DamageNumberKind, ImageScaleMode,
    InventorySlotData, MinimapBlip, ToastEntry, ToastSeverity, WidgetKind, WidgetNode,
};

/// Per-widget delayed-damage ghost bar state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressGhostState {
    /// Latest live bar fill ratio in `[0, 1]`.
    pub current_ratio: f32,
    /// Trailing ghost fill ratio in `[0, 1]`.
    pub ghost_ratio: f32,
    /// Remaining hold countdown in seconds before ghost starts draining.
    pub hold_timer_s: f32,
}

/// Live runtime instance executing a [`HudDocument`].
#[derive(Clone, Debug)]
pub struct HudRuntime {
    /// Active HUD document definition (layout tree + theme + scaling rules).
    pub doc: HudDocument,
    /// Live flat data store (`player.health`, `vehicle.speed`, etc.).
    pub store: DataStore,
    /// Active localisation table.
    pub locale: LocTable,
    /// Active input bindings and device prompt glyphs.
    pub input_map: InputBindingMap,
    /// Active input device family (controls button prompt labels).
    pub active_device: InputDeviceKind,
    /// Current per-widget interaction & alert state map.
    pub states: WidgetStateMap,
    /// Active scalar and color tweens.
    pub tweens: TweenEngine,
    /// Currently focused widget id (for gamepad / keyboard navigation).
    pub focused_id: Option<String>,
    /// Currently pointer-hovered widget id.
    pub hovered_id: Option<String>,
    /// Currently pressed widget id.
    pub pressed_id: Option<String>,
    /// Optional modal focus scope restricting gamepad navigation.
    pub active_focus_scope: Option<String>,
    /// Delayed-damage ghost state per `ProgressBar` widget id.
    pub progress_ghosts: BTreeMap<String, ProgressGhostState>,
    /// Active minimap blips per `MinimapHook` widget id.
    pub minimap_blips: BTreeMap<String, Vec<MinimapBlip>>,
    /// Active floating damage numbers (deterministic order by id).
    pub damage_numbers: Vec<DamageNumber>,
    /// Active notification toasts (deterministic order by id).
    pub toasts: Vec<ToastEntry>,
    /// Inventory slots keyed by `(widget_id, col, row)`.
    pub inventory_slots: BTreeMap<(String, u32, u32), InventorySlotData>,
    /// Selected `(col, row)` per `InventoryGrid` widget id.
    pub inventory_selection: BTreeMap<String, (u32, u32)>,
    /// Selected slice index per `RadialMenu` widget id.
    pub radial_selection: BTreeMap<String, Option<usize>>,
    /// Typewriter revealed-character elapsed time per `DialogSubtitle` widget id.
    pub dialog_elapsed: BTreeMap<String, f32>,
    /// Selected choice index per `DialogSubtitle` widget id.
    pub dialog_choice_index: BTreeMap<String, usize>,
    /// Unbound fallback toggle states keyed by widget id.
    toggle_fallback: BTreeMap<String, bool>,
    /// Unbound fallback slider states keyed by widget id.
    slider_fallback: BTreeMap<String, f32>,
    /// Emitted interaction events waiting for the host game to drain.
    pending_events: Vec<HudEvent>,
    /// Monotonic deterministic id generator for damage numbers and toasts.
    next_ephemeral_id: u64,
}

impl HudRuntime {
    /// Boot a runtime from a [`HudDocument`], seeding data store, locale, input map, and initial states.
    pub fn new(doc: HudDocument) -> Self {
        let store = doc.initial_data.clone();
        let locale = doc.locale.clone();
        let input_map = doc.input_map.clone();
        let mut states = WidgetStateMap::default();
        let mut toggle_fallback = BTreeMap::new();
        let mut slider_fallback = BTreeMap::new();
        let mut inventory_selection = BTreeMap::new();
        let mut dialog_choice_index = BTreeMap::new();
        let mut progress_ghosts = BTreeMap::new();

        doc.root.visit(&mut |node, _| {
            if !node.enabled {
                states.set(&node.id, WidgetState::Disabled);
            } else if let Some(sm) = &node.state_machine {
                states.set(&node.id, sm.initial.clone());
            }
            match &node.kind {
                WidgetKind::Toggle {
                    default_checked, ..
                } => {
                    toggle_fallback.insert(node.id.clone(), *default_checked);
                }
                WidgetKind::Slider { default_value, .. } => {
                    slider_fallback.insert(node.id.clone(), *default_value);
                }
                WidgetKind::InventoryGrid { .. } => {
                    inventory_selection.insert(node.id.clone(), (0, 0));
                }
                WidgetKind::DialogSubtitle { .. } => {
                    dialog_choice_index.insert(node.id.clone(), 0);
                }
                WidgetKind::ProgressBar {
                    binding,
                    delayed_ghost: true,
                    ..
                } => {
                    let r = binding.eval_ratio(&store).unwrap_or(0.0);
                    progress_ghosts.insert(
                        node.id.clone(),
                        ProgressGhostState {
                            current_ratio: r,
                            ghost_ratio: r,
                            hold_timer_s: 0.0,
                        },
                    );
                }
                _ => {}
            }
        });

        Self {
            doc,
            store,
            locale,
            input_map,
            active_device: InputDeviceKind::KeyboardMouse,
            states,
            tweens: TweenEngine::new(),
            focused_id: None,
            hovered_id: None,
            pressed_id: None,
            active_focus_scope: None,
            progress_ghosts,
            minimap_blips: BTreeMap::new(),
            damage_numbers: Vec::new(),
            toasts: Vec::new(),
            inventory_slots: BTreeMap::new(),
            inventory_selection,
            radial_selection: BTreeMap::new(),
            dialog_elapsed: BTreeMap::new(),
            dialog_choice_index,
            toggle_fallback,
            slider_fallback,
            pending_events: Vec::new(),
            next_ephemeral_id: 1,
        }
    }

    /// Drain all [`HudEvent`]s emitted since the last call.
    pub fn drain_events(&mut self) -> Vec<HudEvent> {
        std::mem::take(&mut self.pending_events)
    }

    /// Spawn a floating combat damage number deterministically.
    pub fn spawn_damage_number(
        &mut self,
        screen_pos: [f32; 2],
        value: f32,
        kind: DamageNumberKind,
        lifetime_s: f32,
        rise_px: f32,
        drift_x: f32,
    ) -> u64 {
        let id = self.next_ephemeral_id;
        self.next_ephemeral_id += 1;
        self.damage_numbers.push(DamageNumber {
            id,
            screen_pos,
            value,
            label: None,
            kind,
            age_s: 0.0,
            lifetime_s: lifetime_s.max(0.05),
            rise_px,
            drift_x,
        });
        id
    }

    /// Push a notification toast onto the queue deterministically.
    pub fn push_toast(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        severity: ToastSeverity,
        duration_s: f32,
        icon: Option<String>,
    ) -> u64 {
        let id = self.next_ephemeral_id;
        self.next_ephemeral_id += 1;
        self.toasts.push(ToastEntry {
            id,
            title: title.into(),
            body: body.into(),
            icon,
            severity,
            age_s: 0.0,
            duration_s: duration_s.max(0.1),
        });
        id
    }

    /// Replace blips for a `MinimapHook` widget (sorted deterministically by blip id).
    pub fn set_minimap_blips(&mut self, widget_id: impl Into<String>, mut blips: Vec<MinimapBlip>) {
        blips.sort_by(|a, b| a.id.cmp(&b.id));
        self.minimap_blips.insert(widget_id.into(), blips);
    }

    /// Insert or update an inventory slot on an `InventoryGrid` widget.
    pub fn set_inventory_slot(&mut self, widget_id: impl Into<String>, slot: InventorySlotData) {
        self.inventory_slots
            .insert((widget_id.into(), slot.col, slot.row), slot);
    }

    /// Reset typewriter animation on a `DialogSubtitle` widget.
    pub fn reset_dialog_typewriter(&mut self, widget_id: impl Into<String>) {
        self.dialog_elapsed.insert(widget_id.into(), 0.0);
    }

    /// Advance all deterministic time-based HUD systems by `dt_s` seconds (no wall-clock).
    pub fn step(&mut self, dt_s: f32) {
        let dt = if dt_s.is_finite() { dt_s.max(0.0) } else { 0.0 };

        // 1. Advance tweens.
        self.tweens.step(dt);

        // 2. Step data-driven state machines & delayed-damage progress ghosts.
        let mut ghost_updates: Vec<(String, f32, f32, f32)> = Vec::new();
        let mut machines_to_eval: Vec<(String, crate::state_machine::StateMachineDef)> = Vec::new();
        let mut dialog_ids: Vec<String> = Vec::new();

        self.doc.root.visit(&mut |node, _| {
            if let Some(sm) = &node.state_machine {
                if node.enabled {
                    machines_to_eval.push((node.id.clone(), sm.clone()));
                }
            }
            match &node.kind {
                WidgetKind::ProgressBar {
                    binding,
                    delayed_ghost: true,
                    ghost_delay_s,
                    ghost_drain_per_sec,
                    ..
                } => {
                    let ratio = binding.eval_ratio(&self.store).unwrap_or(0.0);
                    ghost_updates.push((
                        node.id.clone(),
                        ratio,
                        ghost_delay_s.max(0.0),
                        ghost_drain_per_sec.max(0.01),
                    ));
                }
                WidgetKind::DialogSubtitle { typewriter_cps, .. } if *typewriter_cps > 0.0 => {
                    dialog_ids.push(node.id.clone());
                }
                _ => {}
            }
        });

        for (id, sm) in machines_to_eval {
            self.states
                .evaluate_data_machine(&id, &sm, &self.store, &mut self.tweens);
        }

        for (id, live_ratio, delay_s, drain_rate) in ghost_updates {
            let entry = self
                .progress_ghosts
                .entry(id)
                .or_insert(ProgressGhostState {
                    current_ratio: live_ratio,
                    ghost_ratio: live_ratio,
                    hold_timer_s: 0.0,
                });

            if live_ratio < entry.current_ratio - 1e-5 {
                // Damage taken: keep ghost at previous high-water mark and reset hold timer.
                entry.ghost_ratio = entry.ghost_ratio.max(entry.current_ratio);
                entry.hold_timer_s = delay_s;
            } else if live_ratio > entry.ghost_ratio {
                // Healed past ghost: snap ghost immediately to current ratio.
                entry.ghost_ratio = live_ratio;
                entry.hold_timer_s = 0.0;
            }
            entry.current_ratio = live_ratio;

            if entry.ghost_ratio > entry.current_ratio {
                if entry.hold_timer_s > 0.0 {
                    let used = dt.min(entry.hold_timer_s);
                    entry.hold_timer_s -= used;
                    let rem = dt - used;
                    if rem > 0.0 {
                        entry.ghost_ratio =
                            (entry.ghost_ratio - drain_rate * rem).max(entry.current_ratio);
                    }
                } else {
                    entry.ghost_ratio =
                        (entry.ghost_ratio - drain_rate * dt).max(entry.current_ratio);
                }
            }
        }

        for id in dialog_ids {
            *self.dialog_elapsed.entry(id).or_insert(0.0) += dt;
        }

        // 3. Age and prune damage numbers.
        for dmg in &mut self.damage_numbers {
            dmg.age_s += dt;
        }
        self.damage_numbers.retain(|d| d.age_s < d.lifetime_s);

        // 4. Age and prune toasts.
        for toast in &mut self.toasts {
            toast.age_s += dt;
        }
        self.toasts.retain(|t| t.age_s < t.duration_s);

        // Clear dirty keys after consuming frame state.
        self.store.clear_dirty();
    }

    /// Compute responsive layout for `viewport`.
    pub fn compute_layout(&self, viewport: &Viewport, measurer: &dyn TextMeasurer) -> LayoutResult {
        let ctx = LayoutContext {
            theme: &self.doc.theme,
            locale: &self.locale,
            store: &self.store,
            states: &self.states,
            measurer,
        };
        compute_layout(&self.doc, viewport, &ctx)
    }

    /// Build the [`FocusGraph`] from a computed [`LayoutResult`].
    pub fn build_focus_graph(&self, layout: &LayoutResult) -> FocusGraph {
        let mut nodes = Vec::new();
        self.doc.root.visit(&mut |w, _| {
            if let Some(cn) = layout.get(&w.id) {
                nodes.push(FocusNode {
                    id: w.id.clone(),
                    rect: cn.rect,
                    links: w.nav.clone(),
                    scope: w.focus_scope.clone(),
                    focusable: w.focusable && w.enabled && cn.visible,
                });
            }
        });
        FocusGraph::build(nodes)
    }

    /// Ensure `focused_id` points to a valid focusable widget inside `active_focus_scope` if any exists.
    pub fn ensure_valid_focus(&mut self, layout: &LayoutResult) -> Option<String> {
        let graph = self.build_focus_graph(layout);
        if let Some(cur) = self.focused_id.as_deref() {
            if graph.contains(cur) {
                return Some(cur.to_string());
            }
        }
        let next = graph
            .first_focusable(self.active_focus_scope.as_deref())
            .map(str::to_string);
        self.set_focus(next.clone());
        next
    }

    /// Explicitly set focus to `target`, firing state transitions and [`HudEvent::FocusChanged`].
    pub fn set_focus(&mut self, target: Option<String>) {
        if self.focused_id == target {
            return;
        }
        let prev = self.focused_id.clone();
        if let Some(old_id) = &prev {
            if let Some(w) = self.doc.root.find(old_id) {
                self.states.apply_interaction_trigger(
                    old_id,
                    &StateTrigger::OnBlur,
                    w.state_machine.as_ref(),
                    w.enabled,
                    &mut self.tweens,
                );
            }
        }
        if let Some(new_id) = &target {
            if let Some(w) = self.doc.root.find(new_id) {
                self.states.apply_interaction_trigger(
                    new_id,
                    &StateTrigger::OnFocus,
                    w.state_machine.as_ref(),
                    w.enabled,
                    &mut self.tweens,
                );
            }
        }
        self.focused_id = target.clone();
        self.pending_events.push(HudEvent::FocusChanged {
            previous: prev,
            current: target,
        });
    }

    /// Route an input event (gamepad navigation, confirm/cancel, stick axis, or pointer) through the HUD.
    pub fn handle_input(&mut self, event: UiInputEvent, layout: &LayoutResult) {
        match event {
            UiInputEvent::RawPressed(raw) => {
                if let Some(action) = self.input_map.resolve_raw(&raw) {
                    self.handle_action_pressed(action, layout);
                }
            }
            UiInputEvent::ActionPressed(action) => {
                self.handle_action_pressed(action, layout);
            }
            UiInputEvent::ActionReleased(UiAction::Confirm) => {
                if let Some(id) = self.pressed_id.take() {
                    if let Some(w) = self.doc.root.find(&id) {
                        self.states.apply_interaction_trigger(
                            &id,
                            &StateTrigger::OnRelease,
                            w.state_machine.as_ref(),
                            w.enabled,
                            &mut self.tweens,
                        );
                    }
                }
            }
            UiInputEvent::ActionReleased(_) => {}
            UiInputEvent::PointerMove(pos) => {
                let hit = layout.hit_test(pos, &self.doc.root).map(|w| w.id.clone());
                if hit != self.hovered_id {
                    if let Some(old) = self.hovered_id.take() {
                        if let Some(w) = self.doc.root.find(&old) {
                            self.states.apply_interaction_trigger(
                                &old,
                                &StateTrigger::OnUnhover,
                                w.state_machine.as_ref(),
                                w.enabled,
                                &mut self.tweens,
                            );
                        }
                    }
                    if let Some(new_id) = hit {
                        if let Some(w) = self.doc.root.find(&new_id) {
                            self.states.apply_interaction_trigger(
                                &new_id,
                                &StateTrigger::OnHover,
                                w.state_machine.as_ref(),
                                w.enabled,
                                &mut self.tweens,
                            );
                        }
                        self.hovered_id = Some(new_id);
                    }
                }
            }
            UiInputEvent::PointerDown(pos) => {
                let hit_info = layout.hit_test(pos, &self.doc.root).map(|w| {
                    let slider_info = match &w.kind {
                        WidgetKind::Slider {
                            binding, min, max, ..
                        } => Some((binding.clone(), *min, *max)),
                        _ => None,
                    };
                    (
                        w.id.clone(),
                        w.state_machine.clone(),
                        w.enabled,
                        slider_info,
                    )
                });
                if let Some((id, sm, enabled, slider_info)) = hit_info {
                    self.set_focus(Some(id.clone()));
                    self.pressed_id = Some(id.clone());
                    self.states.apply_interaction_trigger(
                        &id,
                        &StateTrigger::OnPress,
                        sm.as_ref(),
                        enabled,
                        &mut self.tweens,
                    );
                    // Handle direct pointer drag/click on Slider.
                    if let Some((binding, min, max)) = slider_info {
                        if let Some(cn) = layout.get(&id) {
                            let t = ((pos[0] - cn.content_rect.x) / cn.content_rect.w.max(1.0))
                                .clamp(0.0, 1.0);
                            let val = min + (max - min) * t;
                            self.set_slider_value(&id, binding.as_deref(), val);
                        }
                    }
                }
            }
            UiInputEvent::PointerUp(pos) => {
                if let Some(pressed) = self.pressed_id.take() {
                    if let Some(w) = self.doc.root.find(&pressed) {
                        let sm = w.state_machine.clone();
                        let enabled = w.enabled;
                        self.states.apply_interaction_trigger(
                            &pressed,
                            &StateTrigger::OnRelease,
                            sm.as_ref(),
                            enabled,
                            &mut self.tweens,
                        );
                    }
                    if let Some(hit) = layout.hit_test(pos, &self.doc.root) {
                        if hit.id == pressed {
                            self.activate_widget(&pressed);
                        }
                    }
                }
            }
            UiInputEvent::StickAxis { x, y } => {
                self.update_radial_menus(x, y, layout);
            }
        }
    }

    fn handle_action_pressed(&mut self, action: UiAction, layout: &LayoutResult) {
        // Check if an open RadialMenu should capture Confirm/Cancel.
        if matches!(action, UiAction::Confirm | UiAction::Cancel) {
            if let Some(radial_id) = self.find_open_radial_menu(layout) {
                if action == UiAction::Confirm {
                    if let Some(Some(idx)) = self.radial_selection.get(&radial_id).copied() {
                        if let Some(WidgetNode {
                            kind: WidgetKind::RadialMenu { slices, .. },
                            ..
                        }) = self.doc.root.find(&radial_id)
                        {
                            if let Some(slice) = slices.get(idx) {
                                if slice.enabled {
                                    self.pending_events.push(HudEvent::RadialSelected {
                                        widget_id: radial_id.clone(),
                                        slice_index: idx,
                                        action_id: slice.action_id.clone(),
                                    });
                                }
                            }
                        }
                    }
                }
                return;
            }
        }

        // Focused slider intercepts NavigateLeft / NavigateRight to nudge its bound value.
        if let Some(fid) = self.focused_id.clone() {
            if let Some(w) = self.doc.root.find(&fid) {
                match (&w.kind, &action) {
                    (
                        WidgetKind::Slider {
                            binding,
                            min,
                            max,
                            step,
                            default_value,
                            ..
                        },
                        UiAction::NavigateLeft | UiAction::NavigateRight,
                    ) => {
                        let cur = binding
                            .as_deref()
                            .and_then(|p| self.store.get_f32(p))
                            .or_else(|| self.slider_fallback.get(&fid).copied())
                            .unwrap_or(*default_value);
                        let delta = if action == UiAction::NavigateRight {
                            *step
                        } else {
                            -*step
                        };
                        let next = (cur + delta).clamp(*min, *max);
                        let b = binding.clone();
                        self.set_slider_value(&fid, b.as_deref(), next);
                        return;
                    }
                    (
                        WidgetKind::InventoryGrid {
                            cols,
                            rows,
                            selected_binding,
                            ..
                        },
                        UiAction::NavigateUp
                        | UiAction::NavigateDown
                        | UiAction::NavigateLeft
                        | UiAction::NavigateRight,
                    ) => {
                        let (c, r) = self
                            .inventory_selection
                            .get(&fid)
                            .copied()
                            .unwrap_or((0, 0));
                        let cols_i = *cols as i32;
                        let rows_i = *rows as i32;
                        let (nc, nr) = match action {
                            UiAction::NavigateLeft => (c as i32 - 1, r as i32),
                            UiAction::NavigateRight => (c as i32 + 1, r as i32),
                            UiAction::NavigateUp => (c as i32, r as i32 - 1),
                            UiAction::NavigateDown => (c as i32, r as i32 + 1),
                            _ => (c as i32, r as i32),
                        };
                        if nc >= 0 && nc < cols_i && nr >= 0 && nr < rows_i {
                            let new_sel = (nc as u32, nr as u32);
                            self.inventory_selection.insert(fid.clone(), new_sel);
                            if let Some(path) = selected_binding {
                                let idx = i64::from(new_sel.1 * (*cols) + new_sel.0);
                                self.store.set_i64(path.clone(), idx);
                            }
                            return;
                        }
                        // Edge of grid falls through to outer FocusGraph navigation!
                    }
                    _ => {}
                }
            }
        }

        match action {
            UiAction::NavigateUp => self.navigate_focus(FocusDirection::Up, layout),
            UiAction::NavigateDown => self.navigate_focus(FocusDirection::Down, layout),
            UiAction::NavigateLeft => self.navigate_focus(FocusDirection::Left, layout),
            UiAction::NavigateRight => self.navigate_focus(FocusDirection::Right, layout),
            UiAction::Confirm => {
                if let Some(fid) = self.focused_id.clone() {
                    self.activate_widget(&fid);
                }
            }
            UiAction::RadialToggle => {
                // Toggle any RadialMenu with an `open_binding` in DataStore.
                let mut open_paths = Vec::new();
                self.doc.root.visit(&mut |w, _| {
                    if let WidgetKind::RadialMenu {
                        open_binding: Some(p),
                        ..
                    } = &w.kind
                    {
                        open_paths.push(p.clone());
                    }
                });
                for p in open_paths {
                    let cur = self.store.get_bool(&p).unwrap_or(false);
                    self.store.set_bool(p, !cur);
                }
            }
            _ => {}
        }
    }

    fn navigate_focus(&mut self, dir: FocusDirection, layout: &LayoutResult) {
        let graph = self.build_focus_graph(layout);
        if graph.is_empty() {
            return;
        }
        let Some(cur) = self.focused_id.as_deref() else {
            let first = graph
                .first_focusable(self.active_focus_scope.as_deref())
                .map(str::to_string);
            self.set_focus(first);
            return;
        };
        if !graph.contains(cur) {
            let first = graph
                .first_focusable(self.active_focus_scope.as_deref())
                .map(str::to_string);
            self.set_focus(first);
            return;
        }
        if let Some(next) = graph.navigate(cur, dir, self.active_focus_scope.as_deref()) {
            self.set_focus(Some(next));
        }
    }

    fn activate_widget(&mut self, widget_id: &str) {
        let Some(w) = self.doc.root.find(widget_id).cloned() else {
            return;
        };
        if !w.enabled {
            return;
        }
        match w.kind {
            WidgetKind::Button { action_id, .. } => {
                self.pending_events.push(HudEvent::ButtonActivated {
                    widget_id: widget_id.to_string(),
                    action_id,
                });
            }
            WidgetKind::Toggle {
                binding,
                default_checked,
                ..
            } => {
                let cur = binding
                    .as_deref()
                    .and_then(|p| self.store.get_bool(p))
                    .or_else(|| self.toggle_fallback.get(widget_id).copied())
                    .unwrap_or(default_checked);
                let next = !cur;
                if let Some(path) = &binding {
                    self.store.set_bool(path.clone(), next);
                }
                self.toggle_fallback.insert(widget_id.to_string(), next);
                self.pending_events.push(HudEvent::ToggleChanged {
                    widget_id: widget_id.to_string(),
                    binding,
                    checked: next,
                });
            }
            WidgetKind::InventoryGrid { .. } => {
                let (col, row) = self
                    .inventory_selection
                    .get(widget_id)
                    .copied()
                    .unwrap_or((0, 0));
                let item_id = self
                    .inventory_slots
                    .get(&(widget_id.to_string(), col, row))
                    .map(|s| s.item_id.clone());
                self.pending_events.push(HudEvent::InventorySlotActivated {
                    widget_id: widget_id.to_string(),
                    col,
                    row,
                    item_id,
                });
            }
            WidgetKind::DialogSubtitle { choices, .. } => {
                let idx = self
                    .dialog_choice_index
                    .get(widget_id)
                    .copied()
                    .unwrap_or(0);
                if let Some(ch) = choices.get(idx) {
                    if ch.enabled {
                        self.pending_events.push(HudEvent::DialogChoiceSelected {
                            widget_id: widget_id.to_string(),
                            choice_index: idx,
                            choice_id: ch.id.clone(),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    fn set_slider_value(&mut self, widget_id: &str, binding: Option<&str>, val: f32) {
        if let Some(path) = binding {
            self.store.set_f64(path.to_string(), f64::from(val));
        }
        self.slider_fallback.insert(widget_id.to_string(), val);
        self.pending_events.push(HudEvent::SliderChanged {
            widget_id: widget_id.to_string(),
            binding: binding.map(str::to_string),
            value: val,
        });
    }

    fn find_open_radial_menu(&self, layout: &LayoutResult) -> Option<String> {
        let mut found = None;
        self.doc.root.visit(&mut |w, _| {
            if found.is_none() {
                if let WidgetKind::RadialMenu { .. } = w.kind {
                    if layout.get(&w.id).is_some_and(|c| c.visible) {
                        found = Some(w.id.clone());
                    }
                }
            }
        });
        found
    }

    fn update_radial_menus(&mut self, stick_x: f32, stick_y: f32, layout: &LayoutResult) {
        let mag = (stick_x * stick_x + stick_y * stick_y).sqrt();
        let mut radials = Vec::new();
        self.doc.root.visit(&mut |w, _| {
            if let WidgetKind::RadialMenu {
                deadzone, slices, ..
            } = &w.kind
            {
                if layout.get(&w.id).is_some_and(|c| c.visible) && !slices.is_empty() {
                    radials.push((w.id.clone(), *deadzone, slices.len()));
                }
            }
        });

        for (id, deadzone, count) in radials {
            if mag < deadzone {
                continue; // Hold previous wedge inside deadzone for AAA magnetic feel.
            }
            // Angle clockwise starting from 12 o'clock (-PI/2).
            let mut angle = stick_y.atan2(stick_x) + FRAC_PI_2;
            if angle < 0.0 {
                angle += TAU;
            }
            let slice_angle = TAU / count as f32;
            let idx = (((angle + slice_angle * 0.5) / slice_angle).floor() as usize) % count;
            self.radial_selection.insert(id, Some(idx));
        }
    }

    /// Perform full layout and emit the deterministic, render-agnostic [`DrawList`].
    pub fn layout_and_render(
        &self,
        viewport: &Viewport,
        measurer: &dyn TextMeasurer,
    ) -> (LayoutResult, DrawList) {
        let layout = self.compute_layout(viewport, measurer);
        let draw_list = self.render(&layout);
        (layout, draw_list)
    }

    /// Emit a deterministic [`DrawList`] from a precomputed [`LayoutResult`].
    pub fn render(&self, layout: &LayoutResult) -> DrawList {
        let mut out = DrawList {
            physical_viewport: layout.viewport.physical_size,
            scale_factor: layout.viewport.scale_factor,
            canvas_rect: layout.viewport.canvas_rect,
            safe_rect: layout.viewport.safe_rect,
            commands: Vec::new(),
        };

        self.emit_subtree(&self.doc.root, layout, &mut out);
        out
    }

    fn emit_subtree(&self, node: &WidgetNode, layout: &LayoutResult, out: &mut DrawList) {
        let Some(cn) = layout.get(&node.id) else {
            return;
        };
        if !cn.visible {
            return;
        }

        let state = self.states.get(&node.id);
        let style = self
            .doc
            .theme
            .resolve_style(&node.style_classes, &node.style, &state);

        // Apply active tween visual transforms (OffsetX, OffsetY, Scale, Opacity, ColorTint).
        let opacity = self
            .tweens
            .get(&node.id, TweenProperty::Opacity)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
            * style.opacity;
        if opacity <= 1e-4 {
            return;
        }
        let off_x = self
            .tweens
            .get(&node.id, TweenProperty::OffsetX)
            .unwrap_or(0.0);
        let off_y = self
            .tweens
            .get(&node.id, TweenProperty::OffsetY)
            .unwrap_or(0.0);
        let scale = self
            .tweens
            .get(&node.id, TweenProperty::Scale)
            .unwrap_or(1.0)
            .max(0.0);
        let rotation = self
            .tweens
            .get(&node.id, TweenProperty::RotationRad)
            .unwrap_or(0.0);

        let rect = apply_visual_transform(cn.rect, off_x, off_y, scale);
        let content_rect = apply_visual_transform(cn.content_rect, off_x, off_y, scale);

        self.emit_widget(
            node,
            cn,
            rect,
            content_rect,
            &style,
            opacity,
            rotation,
            layout,
            out,
        );

        if node.layout.clip_children {
            out.push(DrawCommand::PushClip {
                rect,
                widget_id: node.id.clone(),
            });
        }

        for child_id in &cn.children_draw_order {
            if let Some(child) = node.children.iter().find(|c| c.id == *child_id) {
                self.emit_subtree(child, layout, out);
            }
        }

        if node.layout.clip_children {
            out.push(DrawCommand::PopClip {
                widget_id: node.id.clone(),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_widget(
        &self,
        node: &WidgetNode,
        cn: &ComputedNode,
        rect: Rect,
        content_rect: Rect,
        style: &ResolvedStyle,
        opacity: f32,
        rotation_rad: f32,
        layout: &LayoutResult,
        out: &mut DrawList,
    ) {
        let z = node.layout.z_index;
        let is_focused = self.focused_id.as_deref() == Some(node.id.as_str());
        let bg = self
            .tweens
            .get_color(&node.id)
            .unwrap_or(style.background)
            .mul_alpha(opacity);
        let fg = style.foreground.mul_alpha(opacity);
        let accent = style.accent.mul_alpha(opacity);
        let border = if is_focused {
            Some(accent)
        } else {
            style.border_color.map(|c| c.mul_alpha(opacity))
        };
        let border_w = if is_focused {
            style.border_width.max(2.0)
        } else {
            style.border_width
        };

        // Shared background plate / 9-slice helper for container & interactive widgets.
        let emit_plate = |target: Rect, out: &mut DrawList| {
            if let Some(ns) = &style.nine_slice {
                for patch in compute_nine_slice_patches(target, ns) {
                    out.push(DrawCommand::Image {
                        rect: patch.rect,
                        texture: ns.texture.clone(),
                        uv: patch.uv,
                        tint: ns.tint.mul_alpha(opacity),
                        rotation_rad: 0.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            } else if bg.a > 1e-4 || (border.is_some() && border_w > 0.0) {
                out.push(DrawCommand::Rect {
                    rect: target,
                    fill: bg,
                    border_color: border,
                    border_width: border_w,
                    corner_radius: style.corner_radius,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
        };

        match &node.kind {
            WidgetKind::Panel => {
                emit_plate(rect, out);
            }
            WidgetKind::Label {
                text,
                loc_key,
                binding,
                ..
            } => {
                emit_plate(rect, out);
                let resolved = resolve_label_text(
                    text,
                    loc_key.as_deref(),
                    binding.as_ref(),
                    &self.locale,
                    &self.store,
                );
                let dir = if cn.direction == TextDirection::Auto {
                    detect_text_direction(&resolved)
                } else {
                    cn.direction
                };
                out.push(DrawCommand::Text {
                    rect: content_rect,
                    text: resolved,
                    font: style.font.clone(),
                    color: fg,
                    align: style.text_align,
                    direction: dir,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::Image {
                texture,
                texture_size,
                uv,
                tint,
                scale_mode,
            } => {
                let effective_tint = tint.mul_alpha(opacity);
                if *scale_mode == ImageScaleMode::NineSlice {
                    if let Some(ns) = &style.nine_slice {
                        for patch in compute_nine_slice_patches(rect, ns) {
                            out.push(DrawCommand::Image {
                                rect: patch.rect,
                                texture: texture.clone(),
                                uv: patch.uv,
                                tint: effective_tint,
                                rotation_rad: 0.0,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                        }
                        return;
                    }
                }
                let (dst, final_uv) = fit_image_rect(
                    rect,
                    *texture_size,
                    uv.unwrap_or([0.0, 0.0, 1.0, 1.0]),
                    *scale_mode,
                );
                out.push(DrawCommand::Image {
                    rect: dst,
                    texture: texture.clone(),
                    uv: final_uv,
                    tint: effective_tint,
                    rotation_rad,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::Button {
                text,
                loc_key,
                icon,
                ..
            } => {
                emit_plate(rect, out);
                let label =
                    resolve_key_or_literal(loc_key.as_deref(), text, &self.locale, &self.store);
                let mut text_rect = content_rect;
                if let Some(icon_tex) = icon {
                    let icon_sz = (content_rect.h * 0.7).clamp(14.0, 32.0);
                    let icon_x = if cn.direction.is_rtl() {
                        content_rect.right() - icon_sz
                    } else {
                        content_rect.x
                    };
                    let icon_y = content_rect.y + (content_rect.h - icon_sz) * 0.5;
                    out.push(DrawCommand::Image {
                        rect: Rect::new(icon_x, icon_y, icon_sz, icon_sz),
                        texture: icon_tex.clone(),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        tint: fg,
                        rotation_rad: 0.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    if cn.direction.is_rtl() {
                        text_rect.w = (text_rect.w - icon_sz - 8.0).max(0.0);
                    } else {
                        text_rect.x += icon_sz + 8.0;
                        text_rect.w = (text_rect.w - icon_sz - 8.0).max(0.0);
                    }
                }
                out.push(DrawCommand::Text {
                    rect: text_rect,
                    text: label,
                    font: style.font.clone(),
                    color: fg,
                    align: style.text_align,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::Toggle {
                text,
                loc_key,
                binding,
                default_checked,
            } => {
                emit_plate(rect, out);
                let checked = binding
                    .as_deref()
                    .and_then(|p| self.store.get_bool(p))
                    .or_else(|| self.toggle_fallback.get(&node.id).copied())
                    .unwrap_or(*default_checked);
                let sw_w = 40.0_f32.min(content_rect.w * 0.35);
                let sw_h = 22.0_f32.min(content_rect.h);
                let sw_y = content_rect.y + (content_rect.h - sw_h) * 0.5;
                let (sw_x, label_rect) = if cn.direction.is_rtl() {
                    (
                        content_rect.x,
                        Rect::new(
                            content_rect.x + sw_w + 10.0,
                            content_rect.y,
                            (content_rect.w - sw_w - 10.0).max(0.0),
                            content_rect.h,
                        ),
                    )
                } else {
                    (
                        content_rect.right() - sw_w,
                        Rect::new(
                            content_rect.x,
                            content_rect.y,
                            (content_rect.w - sw_w - 10.0).max(0.0),
                            content_rect.h,
                        ),
                    )
                };
                let track_fill = if checked {
                    accent
                } else {
                    Color::rgba(0.25, 0.28, 0.34, 0.9 * opacity)
                };
                out.push(DrawCommand::Rect {
                    rect: Rect::new(sw_x, sw_y, sw_w, sw_h),
                    fill: track_fill,
                    border_color: border,
                    border_width: 1.0,
                    corner_radius: sw_h * 0.5,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
                let knob_sz = (sw_h - 4.0).max(6.0);
                let knob_x = if checked {
                    sw_x + sw_w - knob_sz - 2.0
                } else {
                    sw_x + 2.0
                };
                out.push(DrawCommand::Rect {
                    rect: Rect::new(knob_x, sw_y + 2.0, knob_sz, knob_sz),
                    fill: Color::WHITE.mul_alpha(opacity),
                    border_color: None,
                    border_width: 0.0,
                    corner_radius: knob_sz * 0.5,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
                let label =
                    resolve_key_or_literal(loc_key.as_deref(), text, &self.locale, &self.store);
                out.push(DrawCommand::Text {
                    rect: label_rect,
                    text: label,
                    font: style.font.clone(),
                    color: fg,
                    align: TextAlign::Start,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::Slider {
                text,
                loc_key,
                binding,
                min,
                max,
                default_value,
                ..
            } => {
                emit_plate(rect, out);
                let val = binding
                    .as_deref()
                    .and_then(|p| self.store.get_f32(p))
                    .or_else(|| self.slider_fallback.get(&node.id).copied())
                    .unwrap_or(*default_value)
                    .clamp(*min, *max);
                let span = (*max - *min).max(1e-5);
                let norm = ((val - *min) / span).clamp(0.0, 1.0);

                let label =
                    resolve_key_or_literal(loc_key.as_deref(), text, &self.locale, &self.store);
                let label_h = (content_rect.h * 0.5).max(16.0);
                out.push(DrawCommand::Text {
                    rect: Rect::new(content_rect.x, content_rect.y, content_rect.w, label_h),
                    text: format!("{label} ({val:.2})"),
                    font: style.font.clone(),
                    color: fg,
                    align: TextAlign::Start,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });

                let track_h = 8.0_f32.min((content_rect.h - label_h).max(4.0));
                let track_y = content_rect.bottom() - track_h - 4.0;
                let track = Rect::new(content_rect.x, track_y, content_rect.w, track_h);
                out.push(DrawCommand::Rect {
                    rect: track,
                    fill: Color::rgba(0.18, 0.20, 0.26, 0.95 * opacity),
                    border_color: None,
                    border_width: 0.0,
                    corner_radius: track_h * 0.5,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
                let fill_w = track.w * norm;
                let fill_x = if cn.direction.is_rtl() {
                    track.right() - fill_w
                } else {
                    track.x
                };
                out.push(DrawCommand::Rect {
                    rect: Rect::new(fill_x, track.y, fill_w, track.h),
                    fill: accent,
                    border_color: None,
                    border_width: 0.0,
                    corner_radius: track_h * 0.5,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
                let thumb_sz = 16.0;
                let thumb_cx = if cn.direction.is_rtl() {
                    track.right() - fill_w
                } else {
                    track.x + fill_w
                };
                out.push(DrawCommand::Rect {
                    rect: Rect::new(
                        thumb_cx - thumb_sz * 0.5,
                        track.y + track.h * 0.5 - thumb_sz * 0.5,
                        thumb_sz,
                        thumb_sz,
                    ),
                    fill: Color::WHITE.mul_alpha(opacity),
                    border_color: Some(accent),
                    border_width: 2.0,
                    corner_radius: thumb_sz * 0.5,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::ProgressBar {
                binding,
                segments,
                fill_color,
                delayed_ghost,
                ghost_color,
                fill_direction,
                label_template,
                ..
            } => {
                emit_plate(rect, out);
                let live_ratio = self
                    .tweens
                    .get(&node.id, TweenProperty::FillRatio)
                    .or_else(|| binding.eval_ratio(&self.store))
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);

                // Emit delayed-damage ghost bar behind live fill when trailing.
                if *delayed_ghost {
                    if let Some(gs) = self.progress_ghosts.get(&node.id) {
                        if gs.ghost_ratio > live_ratio + 1e-4 {
                            let ghost_rect = compute_bar_fill_rect(
                                content_rect,
                                gs.ghost_ratio,
                                *fill_direction,
                                cn.direction,
                            );
                            out.push(DrawCommand::Rect {
                                rect: ghost_rect,
                                fill: ghost_color.mul_alpha(opacity),
                                border_color: None,
                                border_width: 0.0,
                                corner_radius: style.corner_radius,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                        }
                    }
                }

                // Live fill bar.
                if live_ratio > 1e-4 {
                    let fill_rect = compute_bar_fill_rect(
                        content_rect,
                        live_ratio,
                        *fill_direction,
                        cn.direction,
                    );
                    out.push(DrawCommand::Rect {
                        rect: fill_rect,
                        fill: fill_color.mul_alpha(opacity),
                        border_color: None,
                        border_width: 0.0,
                        corner_radius: style.corner_radius,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }

                // Segment dividers.
                if *segments > 1 {
                    let divider_color = Color::rgba(0.04, 0.05, 0.08, 0.85 * opacity);
                    let horizontal = matches!(
                        fill_direction,
                        BarFillDirection::StartToEnd | BarFillDirection::EndToStart
                    );
                    for s in 1..*segments {
                        let frac = s as f32 / *segments as f32;
                        let (from, to) = if horizontal {
                            let x = content_rect.x + content_rect.w * frac;
                            ([x, content_rect.y], [x, content_rect.bottom()])
                        } else {
                            let y = content_rect.y + content_rect.h * frac;
                            ([content_rect.x, y], [content_rect.right(), y])
                        };
                        out.push(DrawCommand::Line {
                            from,
                            to,
                            thickness: 2.0,
                            color: divider_color,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                }

                // Optional formatted overlay label (e.g. "85 / 100").
                if let Some(tpl) = label_template {
                    let text = format_template(tpl, &self.store);
                    out.push(DrawCommand::Text {
                        rect: content_rect,
                        text,
                        font: style.font.clone(),
                        color: fg,
                        align: TextAlign::Center,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            }
            WidgetKind::MinimapHook {
                shape,
                rotate_with_player,
                zoom_binding,
                default_zoom,
                player_pos_binding,
                player_heading_binding,
            } => {
                emit_plate(rect, out);
                let zoom = zoom_binding
                    .as_deref()
                    .and_then(|p| self.store.get_f32(p))
                    .unwrap_or(*default_zoom)
                    .max(0.05);
                let player_pos = player_pos_binding
                    .as_deref()
                    .and_then(|p| self.store.get_vec2(p))
                    .unwrap_or([0.0, 0.0]);
                let heading = player_heading_binding
                    .as_deref()
                    .and_then(|p| self.store.get_f32(p))
                    .unwrap_or(0.0);
                let blips = self
                    .minimap_blips
                    .get(&node.id)
                    .cloned()
                    .unwrap_or_default();
                out.push(DrawCommand::MinimapViewport {
                    rect: content_rect,
                    shape: *shape,
                    rotation_rad: if *rotate_with_player { -heading } else { 0.0 },
                    zoom,
                    player_pos,
                    player_heading_rad: heading,
                    blips,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::Crosshair {
                style: ch_style,
                base_gap,
                max_spread_px,
                arm_length,
                thickness,
                center_dot,
                spread_binding,
                hit_marker_binding,
                hit_marker_color,
            } => {
                let [cx, cy] = rect.center();
                let spread = spread_binding
                    .as_deref()
                    .and_then(|p| self.store.get_f32(p))
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let gap = *base_gap + *max_spread_px * spread;
                let len = *arm_length;
                let th = thickness.max(1.0);

                match ch_style {
                    CrosshairStyle::Cross => {
                        for (from, to) in [
                            ([cx - gap - len, cy], [cx - gap, cy]),
                            ([cx + gap, cy], [cx + gap + len, cy]),
                            ([cx, cy - gap - len], [cx, cy - gap]),
                            ([cx, cy + gap], [cx, cy + gap + len]),
                        ] {
                            out.push(DrawCommand::Line {
                                from,
                                to,
                                thickness: th,
                                color: fg,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                        }
                    }
                    CrosshairStyle::Dot => {}
                    CrosshairStyle::Circle => {
                        out.push(DrawCommand::RadialFill {
                            center: [cx, cy],
                            inner_radius: (gap + len * 0.5 - th).max(1.0),
                            outer_radius: gap + len * 0.5,
                            start_angle_rad: 0.0,
                            sweep_angle_rad: TAU,
                            color: fg,
                            border_color: None,
                            border_width: 0.0,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                    CrosshairStyle::Chevron => {
                        out.push(DrawCommand::Line {
                            from: [cx - len, cy + len * 0.6],
                            to: [cx, cy],
                            thickness: th,
                            color: fg,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                        out.push(DrawCommand::Line {
                            from: [cx, cy],
                            to: [cx + len, cy + len * 0.6],
                            thickness: th,
                            color: fg,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                    CrosshairStyle::Bracket => {
                        for (from, to) in [
                            ([cx - gap, cy - len], [cx - gap, cy + len]),
                            ([cx + gap, cy - len], [cx + gap, cy + len]),
                        ] {
                            out.push(DrawCommand::Line {
                                from,
                                to,
                                thickness: th,
                                color: fg,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                        }
                    }
                }

                if *center_dot {
                    let d = (th * 1.5).max(2.0);
                    out.push(DrawCommand::Rect {
                        rect: Rect::new(cx - d * 0.5, cy - d * 0.5, d, d),
                        fill: fg,
                        border_color: None,
                        border_width: 0.0,
                        corner_radius: d * 0.5,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }

                // Hitmarker diagonal ticks when hit_marker_binding > 0.
                let hit = hit_marker_binding
                    .as_deref()
                    .and_then(|p| self.store.get_f32(p))
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                if hit > 1e-3 {
                    let hc = hit_marker_color.mul_alpha(hit * opacity);
                    let r0 = 5.0;
                    let r1 = 13.0;
                    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        out.push(DrawCommand::Line {
                            from: [cx + sx * r0, cy + sy * r0],
                            to: [cx + sx * r1, cy + sy * r1],
                            thickness: th.max(2.0),
                            color: hc,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                }
            }
            WidgetKind::DamageNumbers {
                base_font_size,
                crit_scale,
                normal_color,
                crit_color,
                heal_color,
                shield_color,
                max_active,
            } => {
                // Keep newest `max_active` damage numbers in deterministic id order.
                let start = self.damage_numbers.len().saturating_sub(*max_active);
                for dmg in &self.damage_numbers[start..] {
                    let t = (dmg.age_s / dmg.lifetime_s.max(0.05)).clamp(0.0, 1.0);
                    let rise = Easing::CubicOut.sample(t) * dmg.rise_px;
                    let alpha = (1.0 - Easing::ExpoIn.sample(t)) * opacity;
                    if alpha <= 1e-3 {
                        continue;
                    }
                    let punch = if t < 0.2 {
                        0.7 + 0.5 * Easing::BackOut.sample(t / 0.2)
                    } else {
                        1.0
                    };
                    let (base_col, kind_scale, prefix) = match dmg.kind {
                        DamageNumberKind::Normal => (*normal_color, 1.0, ""),
                        DamageNumberKind::Crit => (*crit_color, *crit_scale, ""),
                        DamageNumberKind::Heal => (*heal_color, 1.0, "+"),
                        DamageNumberKind::Shield => (*shield_color, 1.0, ""),
                        DamageNumberKind::Blocked => (Color::rgba(0.75, 0.78, 0.84, 1.0), 0.9, ""),
                    };
                    let font_size = *base_font_size * kind_scale * punch;
                    let text = dmg
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("{prefix}{:.0}", dmg.value));
                    let x = dmg.screen_pos[0] + dmg.drift_x * t;
                    let y = dmg.screen_pos[1] - rise;
                    let box_w = (text.len() as f32 * font_size * 0.7).max(40.0);
                    let box_h = font_size * 1.3;
                    let mut font = style.font.clone();
                    font.size = font_size;
                    font.weight = if dmg.kind == DamageNumberKind::Crit {
                        FontWeight::Bold
                    } else {
                        FontWeight::SemiBold
                    };
                    out.push(DrawCommand::Text {
                        rect: Rect::new(x - box_w * 0.5, y - box_h * 0.5, box_w, box_h),
                        text,
                        font,
                        color: base_col.mul_alpha(alpha),
                        align: TextAlign::Center,
                        direction: TextDirection::Ltr,
                        shadow: style.text_shadow.or(Some(crate::types::TextShadow {
                            offset: [1.5, 1.5],
                            color: Color::rgba(0.0, 0.0, 0.0, 0.85 * alpha),
                        })),
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            }
            WidgetKind::AbilityIcon {
                icon,
                prompt_action,
                cooldown_binding,
                charges_binding,
                usable_binding,
                sweep_color,
            } => {
                emit_plate(rect, out);
                let usable = usable_binding
                    .as_deref()
                    .and_then(|p| self.store.get_bool(p))
                    .unwrap_or(true);
                let icon_tint = if usable {
                    Color::WHITE.mul_alpha(opacity)
                } else {
                    Color::rgba(0.45, 0.48, 0.54, 0.75 * opacity)
                };
                out.push(DrawCommand::Image {
                    rect: content_rect,
                    texture: icon.clone(),
                    uv: [0.0, 0.0, 1.0, 1.0],
                    tint: icon_tint,
                    rotation_rad: 0.0,
                    z_index: z,
                    widget_id: node.id.clone(),
                });

                // Cooldown radial sweep + numeric countdown.
                if let Some(cd_bind) = cooldown_binding {
                    let ratio = cd_bind.eval_ratio(&self.store).unwrap_or(0.0);
                    if ratio > 1e-3 {
                        let [cx, cy] = content_rect.center();
                        let radius = content_rect.w.min(content_rect.h) * 0.5;
                        out.push(DrawCommand::RadialFill {
                            center: [cx, cy],
                            inner_radius: 0.0,
                            outer_radius: radius,
                            start_angle_rad: -FRAC_PI_2,
                            sweep_angle_rad: TAU * ratio,
                            color: sweep_color.mul_alpha(opacity),
                            border_color: None,
                            border_width: 0.0,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                        if let Some(secs) = self.store.get_f32(&cd_bind.path) {
                            let label = if secs >= 1.0 {
                                format!("{secs:.0}")
                            } else {
                                format!("{secs:.1}")
                            };
                            out.push(DrawCommand::Text {
                                rect: content_rect,
                                text: label,
                                font: FontSpec::new(
                                    style.font.family.clone(),
                                    (style.font.size * 1.1).max(16.0),
                                    FontWeight::Bold,
                                ),
                                color: fg,
                                align: TextAlign::Center,
                                direction: TextDirection::Ltr,
                                shadow: style.text_shadow,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                        }
                    }
                }

                // Charges / stacks badge in top-end corner.
                if let Some(ch_path) = charges_binding {
                    if let Some(charges) = self.store.get_i64(ch_path) {
                        let badge_w = 22.0;
                        let badge_h = 18.0;
                        let bx = if cn.direction.is_rtl() {
                            rect.x + 2.0
                        } else {
                            rect.right() - badge_w - 2.0
                        };
                        let badge_rect = Rect::new(bx, rect.y + 2.0, badge_w, badge_h);
                        out.push(DrawCommand::Rect {
                            rect: badge_rect,
                            fill: Color::rgba(0.06, 0.08, 0.12, 0.92 * opacity),
                            border_color: Some(accent),
                            border_width: 1.0,
                            corner_radius: 4.0,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                        out.push(DrawCommand::Text {
                            rect: badge_rect,
                            text: charges.to_string(),
                            font: FontSpec::new(style.font.family.clone(), 12.0, FontWeight::Bold),
                            color: fg,
                            align: TextAlign::Center,
                            direction: TextDirection::Ltr,
                            shadow: None,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                }

                // Input prompt badge at bottom center.
                if !prompt_action.is_empty() {
                    let prompt = self.input_map.prompt_for(prompt_action, self.active_device);
                    let ph = 18.0;
                    let pw = (prompt.len() as f32 * 9.0 + 10.0).max(24.0);
                    let prect = Rect::new(
                        rect.center()[0] - pw * 0.5,
                        rect.bottom() - ph * 0.7,
                        pw,
                        ph,
                    );
                    out.push(DrawCommand::Rect {
                        rect: prect,
                        fill: Color::rgba(0.08, 0.10, 0.14, 0.94 * opacity),
                        border_color: Some(fg.mul_alpha(0.6)),
                        border_width: 1.0,
                        corner_radius: 4.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    out.push(DrawCommand::Text {
                        rect: prect,
                        text: prompt.to_string(),
                        font: FontSpec::new(style.font.family.clone(), 12.0, FontWeight::SemiBold),
                        color: fg,
                        align: TextAlign::Center,
                        direction: TextDirection::Ltr,
                        shadow: None,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            }
            WidgetKind::InventoryGrid {
                cols,
                rows,
                slot_size,
                slot_gap,
                selected_binding,
            } => {
                emit_plate(rect, out);
                let selected = selected_binding
                    .as_deref()
                    .and_then(|p| self.store.get_i64(p))
                    .map(|idx| {
                        let idx = idx.max(0) as u32;
                        (idx % (*cols).max(1), idx / (*cols).max(1))
                    })
                    .or_else(|| self.inventory_selection.get(&node.id).copied());

                for r in 0..*rows {
                    for c in 0..*cols {
                        let visual_c = if cn.direction.is_rtl() && node.layout.mirror_in_rtl {
                            cols.saturating_sub(1).saturating_sub(c)
                        } else {
                            c
                        };
                        let sx = content_rect.x + visual_c as f32 * (*slot_size + *slot_gap);
                        let sy = content_rect.y + r as f32 * (*slot_size + *slot_gap);
                        let srect = Rect::new(sx, sy, *slot_size, *slot_size);
                        let is_sel = selected == Some((c, r));
                        let slot_data = self.inventory_slots.get(&(node.id.clone(), c, r));
                        let slot_border = if is_sel {
                            Some(accent)
                        } else if let Some(sd) = slot_data {
                            Some(sd.rarity_color.mul_alpha(opacity))
                        } else {
                            Some(Color::rgba(0.32, 0.36, 0.44, 0.7 * opacity))
                        };
                        out.push(DrawCommand::Rect {
                            rect: srect,
                            fill: Color::rgba(0.10, 0.12, 0.17, 0.88 * opacity),
                            border_color: slot_border,
                            border_width: if is_sel { 2.5 } else { 1.5 },
                            corner_radius: 4.0,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                        if let Some(sd) = slot_data {
                            let icon_rect = srect.inset(crate::types::Edges::uniform(6.0));
                            out.push(DrawCommand::Image {
                                rect: icon_rect,
                                texture: sd.icon.clone(),
                                uv: [0.0, 0.0, 1.0, 1.0],
                                tint: Color::WHITE.mul_alpha(opacity),
                                rotation_rad: 0.0,
                                z_index: z,
                                widget_id: node.id.clone(),
                            });
                            if sd.quantity > 1 {
                                let qrect = Rect::new(
                                    srect.right() - 24.0,
                                    srect.bottom() - 18.0,
                                    22.0,
                                    16.0,
                                );
                                out.push(DrawCommand::Text {
                                    rect: qrect,
                                    text: sd.quantity.to_string(),
                                    font: FontSpec::new(
                                        style.font.family.clone(),
                                        12.0,
                                        FontWeight::Bold,
                                    ),
                                    color: fg,
                                    align: TextAlign::End,
                                    direction: TextDirection::Ltr,
                                    shadow: style.text_shadow,
                                    z_index: z,
                                    widget_id: node.id.clone(),
                                });
                            }
                        }
                    }
                }
            }
            WidgetKind::Tooltip {
                title_key,
                body_key,
                title_binding,
                body_binding,
                anchor_widget_id,
                ..
            } => {
                // Anchor next to target widget if specified, then clamp inside safe_rect.
                let mut tip_rect = rect;
                if let Some(anchor_id) = anchor_widget_id {
                    if let Some(target_cn) = layout.get(anchor_id) {
                        tip_rect.x = target_cn.rect.right() + 10.0;
                        tip_rect.y = target_cn.rect.y;
                    }
                }
                tip_rect = tip_rect.clamp_within(layout.viewport.safe_rect);
                let inner = tip_rect.inset(style.padding);

                emit_plate(tip_rect, out);
                let title = title_binding
                    .as_deref()
                    .and_then(|p| self.store.get_str(p))
                    .map(str::to_string)
                    .unwrap_or_else(|| self.locale.format_key(title_key, &self.store));
                let body = body_binding
                    .as_deref()
                    .and_then(|p| self.store.get_str(p))
                    .map(str::to_string)
                    .unwrap_or_else(|| self.locale.format_key(body_key, &self.store));

                let title_h = style.font.size * style.font.line_height;
                let mut title_font = style.font.clone();
                title_font.weight = FontWeight::Bold;
                out.push(DrawCommand::Text {
                    rect: Rect::new(inner.x, inner.y, inner.w, title_h),
                    text: title,
                    font: title_font,
                    color: accent,
                    align: TextAlign::Start,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
                out.push(DrawCommand::Text {
                    rect: Rect::new(
                        inner.x,
                        inner.y + title_h + 4.0,
                        inner.w,
                        (inner.h - title_h - 4.0).max(0.0),
                    ),
                    text: body,
                    font: style.font.clone(),
                    color: fg,
                    align: TextAlign::Start,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });
            }
            WidgetKind::DialogSubtitle {
                speaker_key,
                body_key,
                speaker_binding,
                body_binding,
                portrait,
                typewriter_cps,
                choices,
            } => {
                emit_plate(rect, out);
                let mut text_area = content_rect;
                if let Some(tex) = portrait {
                    let psz = (content_rect.h * 0.85).clamp(48.0, 96.0);
                    let px = if cn.direction.is_rtl() {
                        content_rect.right() - psz
                    } else {
                        content_rect.x
                    };
                    out.push(DrawCommand::Image {
                        rect: Rect::new(px, content_rect.y, psz, psz),
                        texture: tex.clone(),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        tint: Color::WHITE.mul_alpha(opacity),
                        rotation_rad: 0.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    if cn.direction.is_rtl() {
                        text_area.w = (text_area.w - psz - 12.0).max(0.0);
                    } else {
                        text_area.x += psz + 12.0;
                        text_area.w = (text_area.w - psz - 12.0).max(0.0);
                    }
                }

                let speaker = speaker_binding
                    .as_deref()
                    .and_then(|p| self.store.get_str(p))
                    .map(str::to_string)
                    .unwrap_or_else(|| self.locale.format_key(speaker_key, &self.store));
                let full_body = body_binding
                    .as_deref()
                    .and_then(|p| self.store.get_str(p))
                    .map(str::to_string)
                    .unwrap_or_else(|| self.locale.format_key(body_key, &self.store));
                let body = if *typewriter_cps > 0.0 {
                    let elapsed = self.dialog_elapsed.get(&node.id).copied().unwrap_or(0.0);
                    let max_chars = (elapsed * *typewriter_cps).floor().max(0.0) as usize;
                    full_body.chars().take(max_chars).collect()
                } else {
                    full_body
                };

                let sp_h = style.font.size * style.font.line_height;
                let has_speaker = !speaker.is_empty();
                if has_speaker {
                    let mut sp_font = style.font.clone();
                    sp_font.weight = FontWeight::Bold;
                    out.push(DrawCommand::Text {
                        rect: Rect::new(text_area.x, text_area.y, text_area.w, sp_h),
                        text: speaker,
                        font: sp_font,
                        color: accent,
                        align: TextAlign::Start,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }

                let body_y = if !has_speaker {
                    text_area.y
                } else {
                    text_area.y + sp_h + 4.0
                };
                let choices_h = choices.len() as f32 * 36.0;
                let body_h = (text_area.bottom() - body_y - choices_h).max(sp_h);
                out.push(DrawCommand::Text {
                    rect: Rect::new(text_area.x, body_y, text_area.w, body_h),
                    text: body,
                    font: style.font.clone(),
                    color: fg,
                    align: TextAlign::Start,
                    direction: cn.direction,
                    shadow: style.text_shadow,
                    z_index: z,
                    widget_id: node.id.clone(),
                });

                let sel_idx = self.dialog_choice_index.get(&node.id).copied().unwrap_or(0);
                for (i, ch) in choices.iter().enumerate() {
                    let cy = body_y + body_h + i as f32 * 36.0;
                    let crect = Rect::new(text_area.x, cy, text_area.w, 32.0);
                    let active = i == sel_idx;
                    out.push(DrawCommand::Rect {
                        rect: crect,
                        fill: if active {
                            accent.mul_alpha(0.32)
                        } else {
                            Color::rgba(0.14, 0.16, 0.22, 0.8 * opacity)
                        },
                        border_color: if active { Some(accent) } else { None },
                        border_width: if active { 1.5 } else { 0.0 },
                        corner_radius: 4.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    out.push(DrawCommand::Text {
                        rect: crect.inset(crate::types::Edges::symmetric(4.0, 10.0)),
                        text: self.locale.format_key(&ch.text_key, &self.store),
                        font: style.font.clone(),
                        color: if ch.enabled { fg } else { fg.mul_alpha(0.45) },
                        align: TextAlign::Start,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            }
            WidgetKind::NotificationToast {
                max_visible,
                gap,
                grow_upward,
                toast_height,
            } => {
                let start = self.toasts.len().saturating_sub(*max_visible);
                for (slot_idx, toast) in self.toasts[start..].iter().enumerate() {
                    let enter_t = (toast.age_s / 0.22).clamp(0.0, 1.0);
                    let exit_rem = (toast.duration_s - toast.age_s).max(0.0);
                    let exit_t = (exit_rem / 0.25).clamp(0.0, 1.0);
                    let toast_alpha =
                        Easing::CubicOut.sample(enter_t) * Easing::QuadOut.sample(exit_t) * opacity;
                    if toast_alpha <= 1e-3 {
                        continue;
                    }
                    let slide = (1.0 - Easing::CubicOut.sample(enter_t)) * 36.0;
                    let slide_x = if cn.direction.is_rtl() { -slide } else { slide };

                    let y = if *grow_upward {
                        rect.bottom()
                            - (slot_idx as f32 + 1.0) * *toast_height
                            - slot_idx as f32 * *gap
                    } else {
                        rect.y + slot_idx as f32 * (*toast_height + *gap)
                    };
                    let trect = Rect::new(rect.x + slide_x, y, rect.w, *toast_height);
                    let sev_color = match toast.severity {
                        ToastSeverity::Info => accent,
                        ToastSeverity::Success => Color::rgba(0.24, 0.85, 0.45, 1.0),
                        ToastSeverity::Warning => Color::rgba(0.95, 0.72, 0.16, 1.0),
                        ToastSeverity::Error => Color::rgba(0.94, 0.28, 0.28, 1.0),
                    }
                    .mul_alpha(toast_alpha);

                    out.push(DrawCommand::Rect {
                        rect: trect,
                        fill: bg.mul_alpha(toast_alpha).composite_over(Color::rgba(
                            0.08,
                            0.10,
                            0.14,
                            0.92 * toast_alpha,
                        )),
                        border_color: Some(sev_color),
                        border_width: 1.5,
                        corner_radius: style.corner_radius.max(6.0),
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    // Severity accent bar along leading edge.
                    let bar_x = if cn.direction.is_rtl() {
                        trect.right() - 4.0
                    } else {
                        trect.x
                    };
                    out.push(DrawCommand::Rect {
                        rect: Rect::new(bar_x, trect.y, 4.0, trect.h),
                        fill: sev_color,
                        border_color: None,
                        border_width: 0.0,
                        corner_radius: 0.0,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });

                    let inner = trect.inset(crate::types::Edges::new(8.0, 12.0, 8.0, 14.0));
                    let mut title_font = style.font.clone();
                    title_font.weight = FontWeight::Bold;
                    out.push(DrawCommand::Text {
                        rect: Rect::new(inner.x, inner.y, inner.w, inner.h * 0.5),
                        text: self.locale.format_key(&toast.title, &self.store),
                        font: title_font,
                        color: fg.mul_alpha(toast_alpha),
                        align: TextAlign::Start,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                    out.push(DrawCommand::Text {
                        rect: Rect::new(inner.x, inner.y + inner.h * 0.5, inner.w, inner.h * 0.5),
                        text: self.locale.format_key(&toast.body, &self.store),
                        font: style.font.clone(),
                        color: fg.mul_alpha(toast_alpha * 0.85),
                        align: TextAlign::Start,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }
            }
            WidgetKind::RadialMenu {
                inner_radius,
                outer_radius,
                slices,
                ..
            } => {
                if slices.is_empty() {
                    return;
                }
                let center = rect.center();
                let count = slices.len();
                let step_rad = TAU / count as f32;
                let gap_rad = (0.04_f32).min(step_rad * 0.15);
                let selected = self.radial_selection.get(&node.id).copied().flatten();

                for (i, slice) in slices.iter().enumerate() {
                    let mid = -FRAC_PI_2 + i as f32 * step_rad;
                    let start = mid - (step_rad - gap_rad) * 0.5;
                    let sweep = (step_rad - gap_rad).max(0.02);
                    let is_sel = selected == Some(i);
                    let wedge_col = if is_sel {
                        slice.color.unwrap_or(accent).mul_alpha(0.92 * opacity)
                    } else if slice.enabled {
                        bg.composite_over(Color::rgba(0.10, 0.13, 0.19, 0.86 * opacity))
                    } else {
                        Color::rgba(0.10, 0.11, 0.14, 0.5 * opacity)
                    };
                    let outer_r = if is_sel {
                        outer_radius + 6.0
                    } else {
                        *outer_radius
                    };
                    out.push(DrawCommand::RadialFill {
                        center,
                        inner_radius: *inner_radius,
                        outer_radius: outer_r,
                        start_angle_rad: start,
                        sweep_angle_rad: sweep,
                        color: wedge_col,
                        border_color: Some(if is_sel {
                            Color::WHITE.mul_alpha(opacity)
                        } else {
                            Color::rgba(0.35, 0.42, 0.52, 0.65 * opacity)
                        }),
                        border_width: if is_sel { 2.0 } else { 1.0 },
                        z_index: z,
                        widget_id: node.id.clone(),
                    });

                    let label_r = (*inner_radius + *outer_radius) * 0.5;
                    let lx = center[0] + label_r * mid.cos();
                    let ly = center[1] + label_r * mid.sin();
                    if let Some(icon) = &slice.icon {
                        out.push(DrawCommand::Image {
                            rect: Rect::new(lx - 14.0, ly - 22.0, 28.0, 28.0),
                            texture: icon.clone(),
                            uv: [0.0, 0.0, 1.0, 1.0],
                            tint: Color::WHITE.mul_alpha(opacity),
                            rotation_rad: 0.0,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                    let label = self.locale.format_key(&slice.label_key, &self.store);
                    out.push(DrawCommand::Text {
                        rect: Rect::new(lx - 54.0, ly + 8.0, 108.0, 20.0),
                        text: label,
                        font: style.font.clone(),
                        color: if slice.enabled {
                            fg
                        } else {
                            fg.mul_alpha(0.45)
                        },
                        align: TextAlign::Center,
                        direction: cn.direction,
                        shadow: style.text_shadow,
                        z_index: z,
                        widget_id: node.id.clone(),
                    });
                }

                // Center hub showing currently highlighted slice name.
                if let Some(idx) = selected {
                    if let Some(slice) = slices.get(idx) {
                        let r = (*inner_radius - 6.0).max(16.0);
                        out.push(DrawCommand::Text {
                            rect: Rect::new(center[0] - r, center[1] - 12.0, r * 2.0, 24.0),
                            text: self.locale.format_key(&slice.label_key, &self.store),
                            font: FontSpec::new(style.font.family.clone(), 14.0, FontWeight::Bold),
                            color: fg,
                            align: TextAlign::Center,
                            direction: cn.direction,
                            shadow: style.text_shadow,
                            z_index: z,
                            widget_id: node.id.clone(),
                        });
                    }
                }
            }
        }
    }
}

fn apply_visual_transform(r: Rect, off_x: f32, off_y: f32, scale: f32) -> Rect {
    if (scale - 1.0).abs() <= 1e-5 && off_x.abs() <= 1e-5 && off_y.abs() <= 1e-5 {
        return r;
    }
    let [cx, cy] = r.center();
    let nw = r.w * scale;
    let nh = r.h * scale;
    Rect::new(cx - nw * 0.5 + off_x, cy - nh * 0.5 + off_y, nw, nh)
}

fn compute_bar_fill_rect(
    bar: Rect,
    ratio: f32,
    dir: BarFillDirection,
    text_dir: TextDirection,
) -> Rect {
    let r = ratio.clamp(0.0, 1.0);
    let effective = match (dir, text_dir.is_rtl()) {
        (BarFillDirection::StartToEnd, true) => BarFillDirection::EndToStart,
        (BarFillDirection::EndToStart, true) => BarFillDirection::StartToEnd,
        (other, _) => other,
    };
    match effective {
        BarFillDirection::StartToEnd => Rect::new(bar.x, bar.y, bar.w * r, bar.h),
        BarFillDirection::EndToStart => {
            let fw = bar.w * r;
            Rect::new(bar.right() - fw, bar.y, fw, bar.h)
        }
        BarFillDirection::BottomToTop => {
            let fh = bar.h * r;
            Rect::new(bar.x, bar.bottom() - fh, bar.w, fh)
        }
        BarFillDirection::TopToBottom => Rect::new(bar.x, bar.y, bar.w, bar.h * r),
    }
}

fn fit_image_rect(
    rect: Rect,
    tex_size: Option<[f32; 2]>,
    uv: [f32; 4],
    mode: ImageScaleMode,
) -> (Rect, [f32; 4]) {
    let Some([tw, th]) = tex_size else {
        return (rect, uv);
    };
    if tw <= 0.0 || th <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        return (rect, uv);
    }
    let src_ar = tw / th;
    let dst_ar = rect.w / rect.h;
    match mode {
        ImageScaleMode::Stretch | ImageScaleMode::NineSlice => (rect, uv),
        ImageScaleMode::Contain => {
            if src_ar > dst_ar {
                let h = rect.w / src_ar;
                (
                    Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h),
                    uv,
                )
            } else {
                let w = rect.h * src_ar;
                (
                    Rect::new(rect.x + (rect.w - w) * 0.5, rect.y, w, rect.h),
                    uv,
                )
            }
        }
        ImageScaleMode::Cover => {
            let [u0, v0, u1, v1] = uv;
            if src_ar > dst_ar {
                let frac = dst_ar / src_ar;
                let du = (u1 - u0) * (1.0 - frac) * 0.5;
                (rect, [u0 + du, v0, u1 - du, v1])
            } else {
                let frac = src_ar / dst_ar;
                let dv = (v1 - v0) * (1.0 - frac) * 0.5;
                (rect, [u0, v0 + dv, u1, v1 - dv])
            }
        }
    }
}

/// Helper: convert degrees to radians (used in radial math & tests).
#[inline]
pub fn deg_to_rad(deg: f32) -> f32 {
    deg * (PI / 180.0)
}
