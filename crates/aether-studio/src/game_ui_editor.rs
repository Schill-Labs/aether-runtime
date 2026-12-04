use crate::subsystems::{EditorSubsystem, GameUiEditorState, StudioTab, SubsystemContext};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::scene::{
    Anchor, ColorblindMode, DialogueChoiceSpec, DialogueNodeSpec, DialogueTree, FocusDir,
    HudDocument, HudWidgetKind, HudWidgetSpec, InventoryLayoutSpec, InventorySlotState,
    LocaleTable, MenuItemKind, MenuItemSpec, MenuScreenSpec, UiActivationResult, UiLayoutEngine,
    UiQuad,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameUiDocMode {
    Hud,
    Menu,
    Inventory,
    Dialogue,
}

impl GameUiDocMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hud => "hud",
            Self::Menu => "menu",
            Self::Inventory => "inventory",
            Self::Dialogue => "dialogue",
        }
    }
}

/// Declarative Game HUD / Menu / Inventory / Dialogue UI Editor (`M4.2-F6b`).
pub struct GameUiSubsystem {
    pub mode: GameUiDocMode,
    pub hud: HudDocument,
    pub menu: MenuScreenSpec,
    pub inventory: InventoryLayoutSpec,
    pub dialogue: DialogueTree,
    pub active_dialogue_node: String,
    pub dialogue_vars: HashMap<String, f32>,
    pub engine: UiLayoutEngine,
    pub preview_quads: Vec<UiQuad>,
    pub validation_issues: Vec<String>,
    pub last_activation: Option<UiActivationResult>,
    pub show_hud_in_pie: bool,
    pub preview_rect: Option<Rect>,
    initialized: bool,
}

impl Default for GameUiSubsystem {
    fn default() -> Self {
        Self::new()
    }
}

impl GameUiSubsystem {
    pub fn new() -> Self {
        let hud = HudDocument {
            name: "StarterHud".to_string(),
            widgets: vec![
                HudWidgetSpec {
                    id: 101,
                    kind: HudWidgetKind::StatBar {
                        label_key: "hud.health".to_string(),
                        value: 85.0,
                        max_value: 100.0,
                        icon_key: Some("icon.heart".to_string()),
                    },
                    anchor: Anchor::TopLeft,
                    offset: [24.0, 24.0],
                    size: [260.0, 26.0],
                    color: [0.85, 0.22, 0.26, 0.95],
                    visible: true,
                },
                HudWidgetSpec {
                    id: 102,
                    kind: HudWidgetKind::StatBar {
                        label_key: "hud.stamina".to_string(),
                        value: 64.0,
                        max_value: 100.0,
                        icon_key: None,
                    },
                    anchor: Anchor::TopLeft,
                    offset: [24.0, 58.0],
                    size: [220.0, 20.0],
                    color: [0.22, 0.80, 0.42, 0.95],
                    visible: true,
                },
                HudWidgetSpec {
                    id: 103,
                    kind: HudWidgetKind::ObjectiveText {
                        key: "hud.objective".to_string(),
                        font_size: 18.0,
                    },
                    anchor: Anchor::TopRight,
                    offset: [-24.0, 24.0],
                    size: [300.0, 32.0],
                    color: [0.95, 0.92, 0.78, 1.0],
                    visible: true,
                },
                HudWidgetSpec {
                    id: 104,
                    kind: HudWidgetKind::HotbarGrid {
                        cols: 4,
                        rows: 1,
                        slot_px: 56.0,
                    },
                    anchor: Anchor::BottomCenter,
                    offset: [0.0, -24.0],
                    size: [240.0, 60.0],
                    color: [0.18, 0.22, 0.28, 0.92],
                    visible: true,
                },
            ],
        };

        let menu = MenuScreenSpec {
            node_id: 201,
            title_key: "menu.pause".to_string(),
            anchor: Anchor::Center,
            offset: [0.0, 0.0],
            size: [340.0, 240.0],
            item_height: 32.0,
            color: [0.14, 0.19, 0.28, 0.94],
            items: vec![
                MenuItemSpec {
                    id: "resume".to_string(),
                    label_key: "menu.resume".to_string(),
                    kind: MenuItemKind::Button,
                    enabled: true,
                },
                MenuItemSpec {
                    id: "subtitles".to_string(),
                    label_key: "menu.subtitles".to_string(),
                    kind: MenuItemKind::Toggle { checked: true },
                    enabled: true,
                },
                MenuItemSpec {
                    id: "volume".to_string(),
                    label_key: "menu.volume".to_string(),
                    kind: MenuItemKind::Slider {
                        value: 0.8,
                        min: 0.0,
                        max: 1.0,
                    },
                    enabled: true,
                },
                MenuItemSpec {
                    id: "quit".to_string(),
                    label_key: "menu.quit".to_string(),
                    kind: MenuItemKind::Button,
                    enabled: true,
                },
            ],
            selected_index: 0,
        };

        let inventory = InventoryLayoutSpec {
            node_id: 301,
            anchor: Anchor::Center,
            offset: [0.0, 0.0],
            cols: 4,
            rows: 2,
            slot_px: 64.0,
            gap_px: 8.0,
            background_color: [0.14, 0.16, 0.22, 0.92],
            slots: vec![
                InventorySlotState {
                    col: 0,
                    row: 0,
                    item_id: "plasma_blade".to_string(),
                    quantity: 1,
                    icon_key: "Sword".to_string(),
                    rarity_color: [0.28, 0.62, 0.95, 0.95],
                },
                InventorySlotState {
                    col: 1,
                    row: 0,
                    item_id: "medkit".to_string(),
                    quantity: 3,
                    icon_key: "Medkit".to_string(),
                    rarity_color: [0.22, 0.78, 0.42, 0.95],
                },
            ],
            selected_slot: Some((0, 0)),
        };

        let mut nodes = HashMap::new();
        nodes.insert(
            "intro".to_string(),
            DialogueNodeSpec {
                id: "intro".to_string(),
                speaker_key: "dlg.warden".to_string(),
                body_key: "dlg.intro_body".to_string(),
                choices: vec![
                    DialogueChoiceSpec {
                        id: "ask_gate".to_string(),
                        text_key: "dlg.choice_gate".to_string(),
                        next_node: Some("gate".to_string()),
                        required_var: None,
                        min_value: 0.0,
                    },
                    DialogueChoiceSpec {
                        id: "bribe".to_string(),
                        text_key: "dlg.choice_bribe".to_string(),
                        next_node: Some("gate".to_string()),
                        required_var: Some("gold".to_string()),
                        min_value: 10.0,
                    },
                ],
            },
        );
        nodes.insert(
            "gate".to_string(),
            DialogueNodeSpec {
                id: "gate".to_string(),
                speaker_key: "dlg.warden".to_string(),
                body_key: "dlg.gate_body".to_string(),
                choices: vec![],
            },
        );
        let dialogue = DialogueTree {
            root_node: "intro".to_string(),
            nodes,
        };

        let mut locale = LocaleTable::new("en-US");
        for (k, en, es) in [
            ("hud.health", "HEALTH", "SALUD"),
            ("hud.stamina", "STAMINA", "AGUANTE"),
            ("hud.objective", "Objective: Reach Gate", "Objetivo: Llegar al Portal"),
            ("menu.pause", "PAUSE MENU", "MENU DE PAUSA"),
            ("menu.resume", "Resume Game", "Reanudar"),
            ("menu.subtitles", "Subtitles", "Subtitulos"),
            ("menu.volume", "Master Volume", "Volumen"),
            ("menu.quit", "Exit PIE", "Salir"),
            ("dlg.warden", "Warden", "Guardian"),
            ("dlg.intro_body", "Halt! Present your pass.", "Alto! Muestra tu pase."),
            ("dlg.choice_gate", "Request entry", "Pedir entrada"),
            ("dlg.choice_bribe", "Offer 10 Gold", "Ofrecer 10 Oro"),
            ("dlg.gate_body", "Gate unlocked.", "Portal desbloqueado."),
        ] {
            locale.insert("en-US", k, en);
            locale.insert("es-ES", k, es);
        }

        let mut engine = UiLayoutEngine::new();
        engine.locale = locale;

        let mut dlg_vars = HashMap::new();
        dlg_vars.insert("gold".to_string(), 15.0);

        Self {
            mode: GameUiDocMode::Hud,
            hud,
            menu,
            inventory,
            dialogue,
            active_dialogue_node: "intro".to_string(),
            dialogue_vars: dlg_vars,
            engine,
            preview_quads: Vec::new(),
            validation_issues: Vec::new(),
            last_activation: None,
            show_hud_in_pie: true,
            preview_rect: None,
            initialized: false,
        }
    }

    pub fn ensure_initialized(&mut self, state: &mut GameUiEditorState) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        if state.preview_width == 0 {
            state.preview_width = 1280;
        }
        if state.preview_height == 0 {
            state.preview_height = 720;
        }
        if state.active_document_kind.is_empty() {
            state.active_document_kind = self.mode.as_str().to_string();
        }
        self.rebuild_and_validate(state);
    }

    pub fn set_mode(&mut self, mode: GameUiDocMode, state: &mut GameUiEditorState) {
        self.mode = mode;
        state.active_document_kind = mode.as_str().to_string();
        state.dirty = true;
        self.rebuild_and_validate(state);
    }

    pub fn rebuild_and_validate(&mut self, state: &mut GameUiEditorState) -> &[UiQuad] {
        let pw = state.preview_width.max(320) as f32;
        let ph = state.preview_height.max(240) as f32;

        self.engine.nodes.clear();
        self.validation_issues.clear();

        match self.mode {
            GameUiDocMode::Hud => {
                for w in &self.hud.widgets {
                    if w.size[0] <= 0.0 || w.size[1] <= 0.0 {
                        self.validation_issues
                            .push(format!("widget #{} has non-positive size", w.id));
                    }
                }
                self.engine.apply_hud_document(&self.hud);
            }
            GameUiDocMode::Menu => {
                if self.menu.items.is_empty() {
                    self.validation_issues.push("menu has zero items".to_string());
                }
                self.engine.apply_menu_screen(&self.menu);
            }
            GameUiDocMode::Inventory => {
                if self.inventory.cols == 0 || self.inventory.rows == 0 {
                    self.validation_issues
                        .push("inventory grid must be >= 1x1".to_string());
                }
                self.engine.apply_inventory_layout(&self.inventory);
            }
            GameUiDocMode::Dialogue => {
                if !self.dialogue.nodes.contains_key(&self.dialogue.root_node) {
                    self.validation_issues
                        .push("dialogue root node missing".to_string());
                }
                for (nid, node) in &self.dialogue.nodes {
                    for ch in &node.choices {
                        if let Some(next) = &ch.next_node {
                            if !self.dialogue.nodes.contains_key(next) {
                                self.validation_issues.push(format!(
                                    "dialogue {nid} choice {} references missing node {next}",
                                    ch.id
                                ));
                            }
                        }
                    }
                }
                self.engine.apply_dialogue_node(
                    401,
                    402,
                    &self.dialogue,
                    &self.active_dialogue_node,
                    &self.dialogue_vars,
                );
            }
        }

        self.preview_quads = self.engine.layout(pw, ph);
        state.dirty = false;
        &self.preview_quads
    }

    pub fn add_hud_widget(&mut self, state: &mut GameUiEditorState) -> u32 {
        let next_id = self
            .hud
            .widgets
            .iter()
            .map(|w| w.id)
            .max()
            .unwrap_or(100)
            .saturating_add(1);
        let idx = self.hud.widgets.len() as f32;
        self.hud.widgets.push(HudWidgetSpec {
            id: next_id,
            kind: HudWidgetKind::StatBar {
                label_key: format!("Stat #{next_id}"),
                value: 50.0,
                max_value: 100.0,
                icon_key: None,
            },
            anchor: Anchor::TopLeft,
            offset: [24.0, 24.0 + idx * 32.0],
            size: [200.0, 22.0],
            color: [0.35, 0.65, 0.95, 0.92],
            visible: true,
        });
        state.selected_widget_id = Some(next_id.to_string());
        state.dirty = true;
        self.rebuild_and_validate(state);
        next_id
    }

    pub fn cycle_colorblind_mode(&mut self, state: &mut GameUiEditorState) -> ColorblindMode {
        self.engine.colorblind_mode = match self.engine.colorblind_mode {
            ColorblindMode::None => ColorblindMode::Protanopia,
            ColorblindMode::Protanopia => ColorblindMode::Deuteranopia,
            ColorblindMode::Deuteranopia => ColorblindMode::Tritanopia,
            ColorblindMode::Tritanopia => ColorblindMode::None,
        };
        self.rebuild_and_validate(state);
        self.engine.colorblind_mode
    }

    pub fn toggle_locale(&mut self, state: &mut GameUiEditorState, locale: &str) {
        self.engine.locale.set_locale(locale);
        self.rebuild_and_validate(state);
    }

    pub fn set_font_scale(&mut self, state: &mut GameUiEditorState, scale: f32) {
        self.engine.font_scale = scale.clamp(0.5, 3.0);
        self.rebuild_and_validate(state);
    }

    pub fn move_focus(&mut self, dir: FocusDir, state: &mut GameUiEditorState) -> Option<u32> {
        let pw = state.preview_width.max(320) as f32;
        let ph = state.preview_height.max(240) as f32;
        let res = self.engine.move_focus(dir, pw, ph);
        if let Some(id) = res {
            state.selected_widget_id = Some(id.to_string());
        }
        self.preview_quads = self.engine.layout(pw, ph);
        res
    }

    pub fn step_selection(&mut self, delta: i32, state: &mut GameUiEditorState) -> Option<usize> {
        let target_node = match self.mode {
            GameUiDocMode::Menu => self.menu.node_id,
            GameUiDocMode::Dialogue => 402,
            _ => return None,
        };
        let next = self.engine.step_list_selection(target_node, delta)?;
        if self.mode == GameUiDocMode::Menu {
            self.menu.selected_index = next;
        }
        let pw = state.preview_width.max(320) as f32;
        let ph = state.preview_height.max(240) as f32;
        self.preview_quads = self.engine.layout(pw, ph);
        Some(next)
    }

    pub fn activate_focused(&mut self, state: &mut GameUiEditorState) -> Option<UiActivationResult> {
        let res = self.engine.activate_focused();
        self.last_activation = res.clone();
        if let Some(UiActivationResult::DialogueChoiceSelected { index, .. }) = &res {
            let avail = self
                .dialogue
                .available_choices(&self.active_dialogue_node, &self.dialogue_vars);
            if let Some(choice) = avail.get(*index) {
                if let Some(next) = &choice.next_node {
                    self.active_dialogue_node = next.clone();
                    self.rebuild_and_validate(state);
                }
            }
        }
        res
    }

    pub fn hit_test_screen_pos(
        &mut self,
        sx: f32,
        sy: f32,
        state: &mut GameUiEditorState,
    ) -> Option<u32> {
        let pr = self.preview_rect?;
        if !pr.contains(sx, sy) {
            return None;
        }
        let pw = state.preview_width.max(320) as f32;
        let ph = state.preview_height.max(240) as f32;
        let lx = ((sx - pr.x) / pr.w.max(1.0)) * pw;
        let ly = ((sy - pr.y) / pr.h.max(1.0)) * ph;
        let hit = self.engine.hit_test(lx, ly, pw, ph);
        if let Some(id) = hit {
            self.engine.focused_id = Some(id);
            state.selected_widget_id = Some(id.to_string());
            self.preview_quads = self.engine.layout(pw, ph);
        }
        hit
    }

    /// Optional HUD overlay drawn inside the PIE viewport when `show_hud_in_pie` is enabled.
    pub fn render_pie_hud_overlay(&self, ui: &mut UiBuilder, bounds: Rect) {
        Self::render_hud_doc_overlay(
            &self.hud,
            self.show_hud_in_pie,
            self.engine.colorblind_mode,
            &self.engine.locale,
            self.engine.font_scale,
            ui,
            bounds,
        );
    }

    pub fn render_hud_doc_overlay(
        hud: &HudDocument,
        show_hud_in_pie: bool,
        colorblind_mode: ColorblindMode,
        locale: &LocaleTable,
        font_scale: f32,
        ui: &mut UiBuilder,
        bounds: Rect,
    ) {
        if !show_hud_in_pie || bounds.w < 160.0 || bounds.h < 90.0 {
            return;
        }
        let mut eng = UiLayoutEngine::new();
        eng.colorblind_mode = colorblind_mode;
        eng.locale = locale.clone();
        eng.font_scale = font_scale;
        eng.apply_hud_document(hud);
        let pw = 1280.0;
        let ph = 720.0;
        let quads = eng.layout(pw, ph);
        let sx = bounds.w / pw;
        let sy = bounds.h / ph;
        for q in quads {
            let rx = bounds.x + q.x * sx;
            let ry = bounds.y + q.y * sy;
            let rw = (q.w * sx).max(2.0);
            let rh = (q.h * sy).max(2.0);
            if rx >= bounds.x && ry >= bounds.y && rx + rw <= bounds.right() && ry + rh <= bounds.bottom()
            {
                ui.draw
                    .push_rect([rx, ry, rw, rh], q.color, [1.0, 1.0, 1.0, 0.25], 0.5, 2.0);
                if let Some(txt) = &q.text {
                    if rh >= 12.0 {
                        ui.draw.push_text(
                            rx + 3.0,
                            ry + 2.0,
                            (ui.ui_scale * 0.65).max(0.5),
                            [0.95, 0.97, 1.0, 1.0],
                            txt,
                        );
                    }
                }
            }
        }
    }
}

impl EditorSubsystem for GameUiSubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_game_ui"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::GameUiEditor
    }

    fn update(&mut self, ctx: &mut SubsystemContext<'_>, _dt_sec: f32) {
        self.ensure_initialized(ctx.game_ui);
        if ctx.active_tab == StudioTab::GameUiEditor && ctx.input.left_clicked {
            let _ = self.hit_test_screen_pos(ctx.input.mouse_x, ctx.input.mouse_y, ctx.game_ui);
        }
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        self.ensure_initialized(ctx.game_ui);
        let pad = 6.0;
        let bar_y = bounds.y + pad;
        let btn_h = 20.0;
        if bar_y + btn_h > bounds.bottom() {
            return;
        }

        let mut bx = bounds.x + pad;
        let cb_label = format!("CB:{:?}", self.engine.colorblind_mode);
        let buttons = [
            ("gui.mode.hud", "HUD", 48.0, self.mode == GameUiDocMode::Hud),
            ("gui.mode.menu", "Menu", 52.0, self.mode == GameUiDocMode::Menu),
            (
                "gui.mode.inv",
                "Inv",
                44.0,
                self.mode == GameUiDocMode::Inventory,
            ),
            (
                "gui.mode.dlg",
                "Dialog",
                58.0,
                self.mode == GameUiDocMode::Dialogue,
            ),
            ("gui.add_widget", "+Widget", 70.0, false),
            ("gui.colorblind", cb_label.as_str(), 88.0, self.engine.colorblind_mode != ColorblindMode::None),
            ("gui.step_next", "Step", 48.0, false),
            ("gui.activate", "Activate", 72.0, false),
            ("gui.pie_hud", "PIE HUD", 68.0, self.show_hud_in_pie),
        ];

        for (id, label, bw, active) in buttons {
            if bx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                id,
                Rect::new(bx, bar_y, bw, btn_h),
                label,
                active,
            ) {
                match id {
                    "gui.mode.hud" => self.set_mode(GameUiDocMode::Hud, ctx.game_ui),
                    "gui.mode.menu" => self.set_mode(GameUiDocMode::Menu, ctx.game_ui),
                    "gui.mode.inv" => self.set_mode(GameUiDocMode::Inventory, ctx.game_ui),
                    "gui.mode.dlg" => self.set_mode(GameUiDocMode::Dialogue, ctx.game_ui),
                    "gui.add_widget" => {
                        self.add_hud_widget(ctx.game_ui);
                    }
                    "gui.colorblind" => {
                        self.cycle_colorblind_mode(ctx.game_ui);
                    }
                    "gui.step_next" => {
                        let _ = self.step_selection(1, ctx.game_ui);
                    }
                    "gui.activate" => {
                        let _ = self.activate_focused(ctx.game_ui);
                    }
                    "gui.pie_hud" => {
                        self.show_hud_in_pie = !self.show_hud_in_pie;
                    }
                    _ => {}
                }
            }
            bx += bw + 4.0;
        }

        let body_y = bar_y + btn_h + 6.0;
        let body_h = bounds.bottom() - body_y - pad;
        if body_h < 32.0 || bounds.w < 120.0 {
            self.preview_rect = None;
            return;
        }

        let left_w = ((bounds.w - pad * 3.0) * 0.34).max(80.0);
        let prev_x = bounds.x + pad + left_w + pad;
        let prev_w = (bounds.right() - pad - prev_x).max(40.0);
        let left_rect = Rect::new(bounds.x + pad, body_y, left_w, body_h);
        let prev_rect = Rect::new(prev_x, body_y, prev_w, body_h);
        self.preview_rect = Some(prev_rect);

        ui.draw.push_rect(
            [left_rect.x, left_rect.y, left_rect.w, left_rect.h],
            ui.palette.bg_panel,
            ui.palette.border,
            1.0,
            4.0,
        );
        ui.label(
            left_rect.x + 6.0,
            left_rect.y + 4.0,
            ui.palette.accent_cyan,
            &format!(
                "Doc: {} ({} quads)",
                self.mode.as_str(),
                self.preview_quads.len()
            ),
        );
        ui.label(
            left_rect.x + 6.0,
            left_rect.y + 22.0,
            ui.palette.text_muted,
            &format!(
                "Focus: {:?} | Sel: {}",
                self.engine.focused_id,
                ctx.game_ui
                    .selected_widget_id
                    .as_deref()
                    .unwrap_or("none")
            ),
        );
        ui.label(
            left_rect.x + 6.0,
            left_rect.y + 40.0,
            if self.validation_issues.is_empty() {
                [0.35, 0.90, 0.45, 1.0]
            } else {
                ui.palette.accent_amber
            },
            &format!("Issues: {}", self.validation_issues.len()),
        );

        // Scaled Game UI live preview canvas
        ui.draw.push_rect(
            [prev_rect.x, prev_rect.y, prev_rect.w, prev_rect.h],
            [0.04, 0.05, 0.08, 0.98],
            ui.palette.accent_cyan,
            1.0,
            4.0,
        );

        let pw = ctx.game_ui.preview_width.max(320) as f32;
        let ph = ctx.game_ui.preview_height.max(240) as f32;
        let sx = prev_rect.w / pw;
        let sy = prev_rect.h / ph;
        for q in &self.preview_quads {
            let rx = prev_rect.x + q.x * sx;
            let ry = prev_rect.y + q.y * sy;
            let rw = (q.w * sx).max(2.0);
            let rh = (q.h * sy).max(2.0);
            if rx + rw < prev_rect.x
                || rx > prev_rect.right()
                || ry + rh < prev_rect.y
                || ry > prev_rect.bottom()
            {
                continue;
            }
            let cx = rx.clamp(prev_rect.x, prev_rect.right());
            let cy = ry.clamp(prev_rect.y, prev_rect.bottom());
            let cw = (rx + rw).min(prev_rect.right()) - cx;
            let ch = (ry + rh).min(prev_rect.bottom()) - cy;
            if cw > 1.0 && ch > 1.0 {
                let border = if q.focused {
                    ui.palette.accent_amber
                } else {
                    [0.85, 0.90, 1.0, 0.35]
                };
                ui.draw.push_rect([cx, cy, cw, ch], q.color, border, 1.0, 2.0);
                if let Some(txt) = &q.text {
                    if ch >= 10.0 && cw >= 18.0 {
                        let max_ch = (cw / 6.0).max(2.0) as usize;
                        let clipped: String = txt.chars().take(max_ch).collect();
                        ui.draw.push_text(
                            cx + 3.0,
                            cy + 2.0,
                            (ui.ui_scale * 0.7).max(0.55),
                            ui.palette.text_primary,
                            &clipped,
                        );
                    }
                }
            }
        }
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}
