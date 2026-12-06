//! Integration tests for gamepad directional focus navigation, input mapping, tweens & easings,
//! widget state machines, two-way bindings, delayed-damage ghost bars, radial menus, and all 16 widgets.

use aether_hud::*;

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn gamepad_directional_focus_navigation_explicit_links_wrap_and_modal_scope() {
    let mut doc = HudDocument::new("focus_nav_test");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };

    // 2x2 grid of buttons inside a panel, with wrap enabled on the top-left button.
    let mut grid = WidgetNode::new("btn_grid", WidgetKind::Panel);
    grid.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    grid.layout.offset = [40.0, 40.0];
    grid.layout.constraints.width = SizeSpec::Fixed(320.0);
    grid.layout.constraints.height = SizeSpec::Fixed(140.0);
    grid.layout.children_layout = LayoutMode::Grid(GridLayout {
        column_tracks: vec![TrackSize::Fraction(1.0), TrackSize::Fraction(1.0)],
        columns: 2,
        row_size: TrackSize::Fixed(56.0),
        col_gap: 16.0,
        row_gap: 16.0,
    });

    for (id, action, wrap) in [
        ("b00", "act_00", true),
        ("b01", "act_01", false),
        ("b10", "act_10", false),
        ("b11", "act_11", false),
    ] {
        let mut b = WidgetNode::new(
            id,
            WidgetKind::Button {
                text: id.to_string(),
                loc_key: None,
                icon: None,
                action_id: action.to_string(),
            },
        );
        b.nav.wrap = wrap;
        b.focus_scope = Some("main".to_string());
        grid.children.push(b);
    }

    // Explicit link override: pressing Right from b11 jumps back to b00.
    grid.children[3].nav.right = Some("b00".to_string());

    // Separate modal button in scope "modal".
    let mut modal_btn = WidgetNode::new(
        "modal_ok",
        WidgetKind::Button {
            text: "OK".to_string(),
            loc_key: None,
            icon: None,
            action_id: "modal_confirm".to_string(),
        },
    );
    modal_btn.focus_scope = Some("modal".to_string());
    modal_btn.layout.anchor_preset = Some(AnchorPreset::Center);
    modal_btn.layout.constraints.width = SizeSpec::Fixed(120.0);
    modal_btn.layout.constraints.height = SizeSpec::Fixed(48.0);

    doc.root.children = vec![grid, modal_btn];

    let mut rt = HudRuntime::new(doc);
    rt.active_focus_scope = Some("main".to_string());
    let layout = rt.compute_layout(&Viewport::hd_1080p(), &ProportionalApproxMeasurer);

    assert_eq!(rt.ensure_valid_focus(&layout).as_deref(), Some("b00"));

    // Navigate Right -> b01, Down -> b11, explicit Right -> b00.
    rt.handle_input(
        UiInputEvent::RawPressed("Gamepad.DPadRight".into()),
        &layout,
    );
    assert_eq!(rt.focused_id.as_deref(), Some("b01"));
    rt.handle_input(UiInputEvent::RawPressed("Gamepad.DPadDown".into()), &layout);
    assert_eq!(rt.focused_id.as_deref(), Some("b11"));
    rt.handle_input(
        UiInputEvent::RawPressed("Gamepad.DPadRight".into()),
        &layout,
    );
    assert_eq!(rt.focused_id.as_deref(), Some("b00"));

    // Wrap Up from b00 wraps to b10 (bottom of same column).
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::NavigateUp), &layout);
    assert_eq!(rt.focused_id.as_deref(), Some("b10"));

    // Confirm activates b10.
    let _ = rt.drain_events();
    rt.handle_input(
        UiInputEvent::RawPressed("Gamepad.FaceSouth".into()),
        &layout,
    );
    assert_eq!(
        rt.drain_events(),
        vec![HudEvent::ButtonActivated {
            widget_id: "b10".into(),
            action_id: "act_10".into(),
        }]
    );

    // Switch to modal focus scope: focus moves cleanly into modal_ok and stays trapped there.
    rt.active_focus_scope = Some("modal".to_string());
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::NavigateLeft), &layout);
    assert_eq!(rt.focused_id.as_deref(), Some("modal_ok"));
}

#[test]
fn two_way_bindings_toggle_slider_and_delayed_damage_ghost_bar() {
    let mut doc = HudDocument::new("bindings_and_ghost");
    doc.initial_data.set_bool("opt.subtitles", false);
    doc.initial_data.set_f64("opt.volume", 0.5);
    doc.initial_data.set_f64("player.health", 100.0);
    doc.initial_data.set_f64("player.max_health", 100.0);

    let mut tgl = WidgetNode::new(
        "tgl_sub",
        WidgetKind::Toggle {
            text: "Subtitles".into(),
            loc_key: None,
            binding: Some("opt.subtitles".into()),
            default_checked: false,
        },
    );
    tgl.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    tgl.layout.constraints.width = SizeSpec::Fixed(240.0);
    tgl.layout.constraints.height = SizeSpec::Fixed(48.0);

    let mut sld = WidgetNode::new(
        "sld_vol",
        WidgetKind::Slider {
            text: "Volume".into(),
            loc_key: None,
            binding: Some("opt.volume".into()),
            min: 0.0,
            max: 1.0,
            step: 0.1,
            default_value: 0.5,
        },
    );
    sld.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    sld.layout.offset = [0.0, 64.0];
    sld.layout.constraints.width = SizeSpec::Fixed(240.0);
    sld.layout.constraints.height = SizeSpec::Fixed(52.0);

    let mut hp = WidgetNode::new(
        "hp_bar",
        WidgetKind::ProgressBar {
            binding: DataBinding::ratio("player.health", "player.max_health"),
            segments: 4,
            fill_color: Color::rgb(0.9, 0.2, 0.2),
            delayed_ghost: true,
            ghost_delay_s: 0.5,
            ghost_drain_per_sec: 0.5,
            ghost_color: Color::rgb(1.0, 0.9, 0.6),
            fill_direction: BarFillDirection::StartToEnd,
            label_template: Some("{player.health:.0}/{player.max_health:.0}".into()),
        },
    );
    hp.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    hp.layout.offset = [0.0, 140.0];
    hp.layout.constraints.width = SizeSpec::Fixed(300.0);
    hp.layout.constraints.height = SizeSpec::Fixed(36.0);
    hp.state_machine = Some(StateMachineDef {
        initial: WidgetState::Normal,
        transitions: vec![
            StateTransition {
                from: None,
                to: WidgetState::Alert,
                condition: StateTrigger::DataRatioThreshold {
                    path: "player.health".into(),
                    max_path: "player.max_health".into(),
                    op: CompareOp::Le,
                    ratio: 0.25,
                },
                tweens: vec![StateTransitionTween {
                    property: TweenProperty::Opacity,
                    from: 1.0,
                    to: 0.6,
                    duration_s: 0.4,
                    easing: Easing::SineInOut,
                    loop_mode: LoopMode::PingPong,
                }],
            },
            StateTransition {
                from: Some(WidgetState::Alert),
                to: WidgetState::Normal,
                condition: StateTrigger::DataRatioThreshold {
                    path: "player.health".into(),
                    max_path: "player.max_health".into(),
                    op: CompareOp::Gt,
                    ratio: 0.25,
                },
                tweens: vec![],
            },
        ],
    });

    doc.root.children = vec![tgl, sld, hp];

    let mut rt = HudRuntime::new(doc);
    let layout = rt.compute_layout(&Viewport::hd_1080p(), &ProportionalApproxMeasurer);

    // Activate toggle -> DataStore flips to true.
    rt.set_focus(Some("tgl_sub".into()));
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::Confirm), &layout);
    assert_eq!(rt.store.get_bool("opt.subtitles"), Some(true));

    // Move down to slider and nudge right twice -> 0.5 -> 0.7.
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::NavigateDown), &layout);
    assert_eq!(rt.focused_id.as_deref(), Some("sld_vol"));
    rt.handle_input(
        UiInputEvent::ActionPressed(UiAction::NavigateRight),
        &layout,
    );
    rt.handle_input(
        UiInputEvent::ActionPressed(UiAction::NavigateRight),
        &layout,
    );
    assert!(approx(rt.store.get_f32("opt.volume").unwrap(), 0.7, 1e-3));

    // Take heavy damage: 100 -> 20 (triggers Alert state machine + ghost trail).
    rt.store.set_f64("player.health", 20.0);
    rt.step(0.25); // Still inside 0.5s ghost hold window!
    assert_eq!(rt.states.get("hp_bar"), WidgetState::Alert);
    let gs = rt.progress_ghosts.get("hp_bar").unwrap();
    assert!(approx(gs.current_ratio, 0.20, 1e-4));
    assert!(
        approx(gs.ghost_ratio, 1.00, 1e-4),
        "ghost should hold during delay"
    );
    assert!(rt.tweens.get("hp_bar", TweenProperty::Opacity).is_some());

    // Step another 0.75s (0.25s finish hold + 0.5s drain at 0.5/s => ghost drops 0.25 to 0.75).
    rt.step(0.75);
    let gs2 = rt.progress_ghosts.get("hp_bar").unwrap();
    assert!(approx(gs2.ghost_ratio, 0.75, 1e-3));

    // DrawList should emit both ghost rect, live fill rect, 3 segment divider lines, and text "20/100".
    let dl = rt.render(&layout);
    let hp_lines = dl
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCommand::Line { widget_id, .. } if widget_id == "hp_bar"))
        .count();
    assert_eq!(hp_lines, 3, "4 segments must emit 3 divider lines");
    assert!(dl.commands.iter().any(|c| matches!(
        c,
        DrawCommand::Text { widget_id, text, .. } if widget_id == "hp_bar" && text == "20/100"
    )));

    // Heal back to 90 -> ghost snaps immediately to 0.9 and state returns to Normal.
    rt.store.set_f64("player.health", 90.0);
    rt.step(0.016);
    assert_eq!(rt.states.get("hp_bar"), WidgetState::Normal);
    assert!(approx(
        rt.progress_ghosts.get("hp_bar").unwrap().ghost_ratio,
        0.9,
        1e-4
    ));
}

#[test]
fn combat_widgets_radial_cooldown_damage_numbers_minimap_tooltip_toasts_and_dialog() {
    let json = include_str!("../../../docs/hud/samples/action_hud.json");
    let doc = HudDocument::from_json_str(json, Some("docs/hud/samples/action_hud.json")).unwrap();
    let mut rt = HudRuntime::new(doc);

    // Switch device to Xbox gamepad so ability prompts show LB/RB.
    rt.active_device = InputDeviceKind::GamepadXbox;
    rt.store.set_f64("weapon.spread", 0.8);
    rt.store.set_f64("weapon.hit_marker", 1.0);
    rt.store.set_bool("hud.tooltip_open", true);
    rt.store.set_bool("hud.radial_open", true);

    rt.set_minimap_blips(
        "radar_minimap",
        vec![
            MinimapBlip {
                id: "enemy_b".into(),
                pos: [10.0, 20.0],
                kind: "enemy".into(),
                color: Color::rgb(1.0, 0.2, 0.2),
                icon: None,
            },
            MinimapBlip {
                id: "ally_a".into(),
                pos: [-5.0, 12.0],
                kind: "ally".into(),
                color: Color::rgb(0.2, 0.9, 0.4),
                icon: None,
            },
        ],
    );
    rt.set_inventory_slot(
        "hotbar_grid",
        InventorySlotData {
            col: 0,
            row: 0,
            item_id: "pulse_rifle".into(),
            name_key: None,
            icon: "textures/T_Hud_Rifle.png".into(),
            quantity: 3,
            rarity_color: Color::rgb(0.3, 0.7, 1.0),
        },
    );
    rt.spawn_damage_number(
        [960.0, 500.0],
        245.0,
        DamageNumberKind::Crit,
        1.0,
        80.0,
        14.0,
    );
    rt.push_toast(
        "CHECKPOINT",
        "Relay Spire approached",
        ToastSeverity::Success,
        3.0,
        None,
    );

    // Step 0.25s so typewriter reveals ~12 chars, damage number rises, and toast slides in.
    rt.step(0.25);

    let vp = Viewport::hd_1080p();
    let (layout, dl) = rt.layout_and_render(&vp, &ProportionalApproxMeasurer);
    assert!(dl.clips_balanced());

    // 1. Minimap hook emitted with deterministically sorted blips ("ally_a" before "enemy_b").
    let minimap = dl.commands.iter().find_map(|c| match c {
        DrawCommand::MinimapViewport { blips, .. } => Some(blips),
        _ => None,
    });
    let blips = minimap.expect("minimap viewport command");
    assert_eq!(blips.len(), 2);
    assert_eq!(blips[0].id, "ally_a");
    assert_eq!(blips[1].id, "enemy_b");

    // 2. Ability cooldown sweep emitted for ability_dash (1.8 / 6.0 = 0.3 of TAU) and Xbox prompt "LB".
    assert!(dl.commands.iter().any(|c| matches!(
        c,
        DrawCommand::RadialFill { widget_id, sweep_angle_rad, .. }
            if widget_id == "ability_dash" && (*sweep_angle_rad - std::f32::consts::TAU * 0.3).abs() < 0.02
    )));
    assert!(dl.commands.iter().any(|c| matches!(
        c,
        DrawCommand::Text { widget_id, text, .. } if widget_id == "ability_dash" && text == "LB"
    )));

    // 3. Crosshair hitmarker + 4 arms = 8 line segments.
    let ch_lines = dl
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCommand::Line { widget_id, .. } if widget_id == "crosshair"))
        .count();
    assert_eq!(ch_lines, 8);

    // 4. Floating damage number emitted with text "245".
    assert!(dl.commands.iter().any(|c| matches!(
        c,
        DrawCommand::Text { widget_id, text, .. } if widget_id == "damage_numbers" && text == "245"
    )));

    // 5. Tooltip clamped strictly inside safe_rect.
    let tip_rect = dl
        .commands
        .iter()
        .find_map(|c| match c {
            DrawCommand::Rect {
                widget_id, rect, ..
            } if widget_id == "ability_tooltip" => Some(*rect),
            _ => None,
        })
        .expect("tooltip plate emitted");
    assert!(tip_rect.is_within(layout.viewport.safe_rect, 0.1));

    // 6. Radial menu stick snapping: right (+1, 0) selects wedge 1 ("equip_blade") out of 4.
    let _ = rt.drain_events();
    rt.handle_input(UiInputEvent::StickAxis { x: 0.9, y: 0.0 }, &layout);
    // Returning inside deadzone keeps selection!
    rt.handle_input(UiInputEvent::StickAxis { x: 0.05, y: -0.05 }, &layout);
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::Confirm), &layout);
    assert_eq!(
        rt.drain_events(),
        vec![HudEvent::RadialSelected {
            widget_id: "weapon_wheel".into(),
            slice_index: 1,
            action_id: "equip_blade".into(),
        }]
    );

    // 7. Typewriter dialog revealed partial prefix after 0.25s at 48 cps (~12 chars).
    let sub_text = dl
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCommand::Text {
                widget_id, text, ..
            } if widget_id == "subtitle_box" => Some(text.as_str()),
            _ => None,
        })
        .nth(1)
        .expect("subtitle body emitted");
    assert_eq!(sub_text.chars().count(), 12);
}

#[test]
fn easing_curves_and_tween_loop_modes_are_deterministic() {
    let curves = [
        Easing::Linear,
        Easing::QuadIn,
        Easing::QuadOut,
        Easing::QuadInOut,
        Easing::CubicIn,
        Easing::CubicOut,
        Easing::CubicInOut,
        Easing::QuartIn,
        Easing::QuartOut,
        Easing::QuartInOut,
        Easing::SineIn,
        Easing::SineOut,
        Easing::SineInOut,
        Easing::ExpoIn,
        Easing::ExpoOut,
        Easing::BackIn,
        Easing::BackOut,
        Easing::ElasticOut,
        Easing::BounceOut,
        Easing::Steps { count: 4 },
        Easing::CubicBezier {
            points: [0.22, 1.0, 0.36, 1.0],
        },
    ];
    for curve in curves {
        let s0 = curve.sample(0.0);
        let s1 = curve.sample(1.0);
        assert!(s0.is_finite() && s1.is_finite());
        assert!(approx(s0, 0.0, 1e-3), "{curve:?} start={s0}");
        assert!(approx(s1, 1.0, 1e-3), "{curve:?} end={s1}");
    }
    // BackOut overshoots > 1.0 near t=0.6.
    assert!(Easing::BackOut.sample(0.6) > 1.0);

    // PingPong oscillates smoothly back to `from` after 2*duration.
    let mut eng = TweenEngine::new();
    let mut tr = TweenTrack::new("w", TweenProperty::Scale, 1.0, 1.5, 0.5, Easing::Linear);
    tr.loop_mode = LoopMode::PingPong;
    eng.play(tr);
    eng.step(0.25);
    assert!(approx(
        eng.get("w", TweenProperty::Scale).unwrap(),
        1.25,
        1e-3
    ));
    eng.step(0.50); // t=0.75 -> halfway back down
    assert!(approx(
        eng.get("w", TweenProperty::Scale).unwrap(),
        1.25,
        1e-3
    ));
}

#[test]
fn inventory_grid_navigation_pointer_interaction_and_dialog_choices() {
    let mut doc = HudDocument::new("inv_and_dlg");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };

    let mut inv = WidgetNode::new(
        "bag",
        WidgetKind::InventoryGrid {
            cols: 2,
            rows: 2,
            slot_size: 52.0,
            slot_gap: 8.0,
            selected_binding: Some("inv.sel".into()),
        },
    );
    inv.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    inv.layout.offset = [40.0, 40.0];

    let mut close_btn = WidgetNode::new(
        "btn_close",
        WidgetKind::Button {
            text: "Close".into(),
            loc_key: None,
            icon: None,
            action_id: "close_bag".into(),
        },
    );
    close_btn.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    close_btn.layout.offset = [240.0, 40.0];
    close_btn.layout.constraints.width = SizeSpec::Fixed(100.0);
    close_btn.layout.constraints.height = SizeSpec::Fixed(48.0);

    let mut dlg = WidgetNode::new(
        "npc_dlg",
        WidgetKind::DialogSubtitle {
            speaker_key: "Merchant".into(),
            body_key: "Care to trade?".into(),
            speaker_binding: None,
            body_binding: None,
            portrait: Some("textures/T_Hud_Merchant.png".into()),
            typewriter_cps: 0.0,
            choices: vec![
                DialogChoice {
                    id: "buy".into(),
                    text_key: "Open Shop".into(),
                    enabled: true,
                },
                DialogChoice {
                    id: "leave".into(),
                    text_key: "Farewell".into(),
                    enabled: true,
                },
            ],
        },
    );
    dlg.focusable = true;
    dlg.layout.anchor_preset = Some(AnchorPreset::BottomCenter);
    dlg.layout.constraints.width = SizeSpec::Fixed(520.0);
    dlg.layout.constraints.height = SizeSpec::Fixed(150.0);

    doc.root.children = vec![inv, close_btn, dlg];

    let mut rt = HudRuntime::new(doc);
    rt.set_inventory_slot(
        "bag",
        InventorySlotData {
            col: 1,
            row: 1,
            item_id: "relic_key".into(),
            name_key: None,
            icon: "textures/T_Hud_Key.png".into(),
            quantity: 2,
            rarity_color: Color::rgb(0.95, 0.72, 0.2),
        },
    );

    let layout = rt.compute_layout(&Viewport::hd_1080p(), &ProportionalApproxMeasurer);
    rt.set_focus(Some("bag".into()));

    // Navigate inside 2x2 inventory grid: (0,0) -> (1,0) -> (1,1).
    rt.handle_input(
        UiInputEvent::ActionPressed(UiAction::NavigateRight),
        &layout,
    );
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::NavigateDown), &layout);
    assert_eq!(rt.inventory_selection.get("bag"), Some(&(1, 1)));
    assert_eq!(rt.store.get_i64("inv.sel"), Some(3));

    // Confirm activates slot (1,1) returning "relic_key".
    let _ = rt.drain_events();
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::Confirm), &layout);
    assert_eq!(
        rt.drain_events(),
        vec![HudEvent::InventorySlotActivated {
            widget_id: "bag".into(),
            col: 1,
            row: 1,
            item_id: Some("relic_key".into()),
        }]
    );

    // Pressing Right past the right edge of the grid escapes cleanly to `btn_close`!
    rt.handle_input(
        UiInputEvent::ActionPressed(UiAction::NavigateRight),
        &layout,
    );
    assert_eq!(rt.focused_id.as_deref(), Some("btn_close"));

    // Pointer hover + click on `btn_close`.
    let btn_center = layout.get("btn_close").unwrap().rect.center();
    let _ = rt.drain_events();
    rt.handle_input(UiInputEvent::PointerMove(btn_center), &layout);
    assert_eq!(rt.hovered_id.as_deref(), Some("btn_close"));
    rt.handle_input(UiInputEvent::PointerDown(btn_center), &layout);
    assert_eq!(rt.states.get("btn_close"), WidgetState::Pressed);
    rt.handle_input(UiInputEvent::PointerUp(btn_center), &layout);
    assert!(rt.drain_events().contains(&HudEvent::ButtonActivated {
        widget_id: "btn_close".into(),
        action_id: "close_bag".into(),
    }));

    // Dialog choice activation.
    rt.set_focus(Some("npc_dlg".into()));
    rt.dialog_choice_index.insert("npc_dlg".into(), 1);
    let _ = rt.drain_events();
    rt.handle_input(UiInputEvent::ActionPressed(UiAction::Confirm), &layout);
    assert_eq!(
        rt.drain_events(),
        vec![HudEvent::DialogChoiceSelected {
            widget_id: "npc_dlg".into(),
            choice_index: 1,
            choice_id: "leave".into(),
        }]
    );
}
