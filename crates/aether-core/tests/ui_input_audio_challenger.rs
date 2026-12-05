//! Adversarial challenger tests attempting to break font loading, MTSDF shaping, retained UI
//! layout, survival widgets, action input, and spatial audio under degenerate/hostile inputs.

use aether_core::game_audio::{
    AudioBusId, GameAudioRuntime, PlaySoundRequest, DEFAULT_MAX_AUDIO_VOICES,
};
use aether_core::game_input::{
    parse_generic_hid_gamepad_report, GameInputSystem, GamepadState, InputSourceKind, KeyCode,
    RawInputEvent,
};
use aether_core::ui_font::{shape_text, FontFace, FontStack, GlyphAtlas, TextAlign};
use aether_core::ui_runtime::{UiDrawList, UiRuntime, UiScreenDoc};
use aether_core::ui_widgets::{CraftingWidgetState, InventoryWidgetState, RadialWheelState};

#[test]
fn challenger_font_and_shaper_survive_corrupt_bytes_and_nan_sizes() {
    for bad in [
        vec![],
        vec![0u8; 4],
        vec![0xFFu8; 64],
        b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02\xFF\xFF\xFF\xFF".to_vec(),
        b"\x00\x01\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00".to_vec(),
    ] {
        assert!(FontFace::from_bytes(bad, 0).is_err());
    }

    let fonts = FontStack::with_system_defaults();
    let mut atlas = GlyphAtlas::new(128, 128, 32, 4.0);
    for bad_sz in [0.0, -5.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let shaped = shape_text(&fonts, &mut atlas, "Hello 世界", bad_sz, Some(100.0), Some(2), TextAlign::Center);
        assert!(shaped.glyphs.is_empty(), "invalid font size {bad_sz} must emit 0 glyphs");
    }
    // Overflow small 128x128 atlas with 40+ distinct glyphs: must not panic!
    let shaped = shape_text(
        &fonts,
        &mut atlas,
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz",
        24.0,
        None,
        None,
        TextAlign::Left,
    );
    assert!(shaped.width.is_finite());
}

#[test]
fn challenger_ui_runtime_and_widgets_survive_zero_viewport_nan_and_oob_drops() {
    let fonts = FontStack::with_system_defaults();
    let mut atlas = GlyphAtlas::default();
    let mut rt = UiRuntime::new(UiScreenDoc::default());
    let mut dl = UiDrawList::default();
    // Zero viewport & negative DPI must clamp safely without NaN
    rt.resolve_and_build(0.0, 0.0, -2.0, &fonts, &mut atlas, &mut dl);
    assert!(rt.rects_by_id.values().all(|r| r.x.is_finite() && r.w.is_finite()));

    // Inventory OOB & edge-rotation rejection
    let mut inv = InventoryWidgetState::demo();
    assert!(inv.move_item("nonexistent", [0, 0]).is_err());
    assert!(inv.move_item("timber_1", [99, 99]).is_err());
    assert!(inv.split_stack("medkit_1", [5, 3]).is_err(), "stack of 1 must refuse split");

    // Crafting queue cap at 5 + unknown recipe rejection
    let mut craft = CraftingWidgetState::demo();
    assert!(craft.enqueue("does_not_exist").is_err());
    assert!(craft.enqueue("metal_shelter").is_err(), "locked recipe must fail");
    assert!(!craft.cancel_job(99));

    // Radial wheel with NaN vector must not panic
    let mut wheel = RadialWheelState::default();
    assert_eq!(wheel.update_direction(f32::NAN, f32::INFINITY), None);
}

#[test]
fn challenger_input_survives_nan_axes_root_context_pop_and_short_hid() {
    let mut inp = GameInputSystem::default();
    // Popping root context must never empty the stack
    assert_eq!(inp.pop_context(), None);
    assert_eq!(inp.active_contexts(), &["on_foot"]);

    // NaN/Inf mouse deltas & gamepad sticks must be sanitized
    inp.feed_event(RawInputEvent::MouseDelta { dx: f32::NAN, dy: f32::INFINITY, timestamp_ns: 1 });
    let look = inp.consume_mouse_look(false);
    assert!(look[0].is_finite() && look[1].is_finite());

    let gp = GamepadState {
        connected: true,
        left_stick: [f32::NAN, f32::NEG_INFINITY],
        right_stick: [f32::INFINITY, -f32::NAN],
        ..Default::default()
    };
    inp.feed_event(RawInputEvent::Gamepad(gp, 2));
    let (_, axes) = inp.step(0.016);
    assert!(axes.values().all(|v| v.is_finite()));

    // Short HID reports must return None cleanly
    assert!(parse_generic_hid_gamepad_report(&[], false).is_none());
    assert!(parse_generic_hid_gamepad_report(&[1, 2, 3], true).is_none());

    // Invalid context rebind must return Err
    assert!(inp
        .rebind("no_such_context", "jump", false, InputSourceKind::Key(KeyCode::G), false)
        .is_err());
}

#[test]
fn challenger_audio_survives_nan_positions_and_120_voice_flood() {
    let mut audio = GameAudioRuntime::new(48_000);
    audio.listener.position = [f32::NAN, f32::INFINITY, 0.0];
    for i in 0..120 {
        audio.play_sound_at(PlaySoundRequest {
            name: format!("flood_{i}"),
            bus: AudioBusId::World,
            priority: if i == 0 { 1 } else { 5 },
            spatial: true,
            position: [f32::NAN, f32::INFINITY, -5.0],
            min_dist: -2.0,
            max_dist: 0.0,
            volume_db: 0.0,
            base_db_spl: 80.0,
            pitch: 1.0,
            looping: true,
            samples: vec![0.4; 256],
            sample_rate: 48_000,
        });
    }
    assert_eq!(audio.voices.len(), DEFAULT_MAX_AUDIO_VOICES);
    let pcm = audio.mix_stereo(512);
    assert!(pcm.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    let rep = audio.measure_loudness_at::<aether_core::physics::PhysicsWorld>([f32::NAN, 0.0, 0.0], None);
    assert!(rep.total_db_spl.is_finite());
}
