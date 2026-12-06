//! Integration tests for `aether-diag` coded HUD validation (WCAG contrast, missing bindings,
//! safe area, overlap, tiny touch targets, focus reachability, 9-slice) and deterministic
//! snapshot tests across all 3 sample HUDs.

use aether_hud::*;

fn has_code(report: &aether_diag::Report, code: &str) -> bool {
    report.diagnostics.iter().any(|d| d.code == code)
}

#[test]
fn parse_errors_and_unsupported_schema_emit_coded_diagnostics() {
    let err_parse =
        HudDocument::from_json_str("{ not valid json", Some("bad.hud.json")).unwrap_err();
    assert!(!err_parse.ok);
    assert!(has_code(&err_parse, "AE-HUD-0001"));

    let future = r#"{"schema":"aether.hud.v1","schema_version":99,"name":"future","root":{"id":"r","kind":{"widget":"panel"}}}"#;
    let err_ver = HudDocument::from_json_str(future, Some("future.hud.json")).unwrap_err();
    assert!(!err_ver.ok);
    assert!(has_code(&err_ver, "AE-HUD-0002"));
}

#[test]
fn wcag_contrast_validation_enforces_aa_and_aaa_thresholds() {
    let mut doc = HudDocument::new("contrast_test");
    doc.theme.assumed_world_backdrop = Some(Color::rgb(0.10, 0.12, 0.16));

    // Low-contrast gray-on-dark label (~1.8:1) must fail AE-HUD-0301.
    let mut bad_lbl = WidgetNode::new(
        "low_contrast",
        WidgetKind::Label {
            text: "Hard to read".into(),
            loc_key: None,
            binding: None,
            wrap: false,
        },
    );
    bad_lbl.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    bad_lbl.style.background = Some(Color::rgb(0.12, 0.14, 0.18));
    bad_lbl.style.foreground = Some(Color::rgb(0.28, 0.30, 0.34));

    // Medium-contrast label (~5.1:1): passes AA (4.5:1) but fails AAA (7.0:1).
    let mut aa_only = WidgetNode::new(
        "aa_only",
        WidgetKind::Label {
            text: "AA Compliant".into(),
            loc_key: None,
            binding: None,
            wrap: false,
        },
    );
    aa_only.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    aa_only.layout.offset = [0.0, 50.0];
    aa_only.style.background = Some(Color::rgb(0.05, 0.06, 0.08));
    aa_only.style.foreground = Some(Color::rgb(0.52, 0.56, 0.60));

    // Large bold text (~3.5:1): passes AA large-text (3.0:1)!
    let mut large_bold = WidgetNode::new(
        "large_bold",
        WidgetKind::Label {
            text: "HERO".into(),
            loc_key: None,
            binding: None,
            wrap: false,
        },
    );
    large_bold.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    large_bold.layout.offset = [0.0, 100.0];
    large_bold.style.background = Some(Color::rgb(0.05, 0.06, 0.08));
    large_bold.style.foreground = Some(Color::rgb(0.42, 0.46, 0.50));
    large_bold.style.font = Some(FontSpec::new("Sans", 20.0, FontWeight::Bold));

    doc.root.children = vec![bad_lbl, aa_only, large_bold];

    let vp = Viewport::hd_1080p();
    let m = ProportionalApproxMeasurer;

    let report_aa = validate_hud(
        &doc,
        &doc.initial_data,
        &doc.locale,
        &vp,
        &m,
        &ValidationOptions {
            wcag_level: WcagLevel::Aa,
            ..Default::default()
        },
    );
    let contrast_spans_aa: Vec<_> = report_aa
        .diagnostics
        .iter()
        .filter(|d| d.code == "AE-HUD-0301")
        .filter_map(|d| d.span.as_deref())
        .collect();
    assert_eq!(contrast_spans_aa, vec!["widget:low_contrast"]);

    let report_aaa = validate_hud(
        &doc,
        &doc.initial_data,
        &doc.locale,
        &vp,
        &m,
        &ValidationOptions {
            wcag_level: WcagLevel::Aaa,
            ..Default::default()
        },
    );
    let contrast_spans_aaa: Vec<_> = report_aaa
        .diagnostics
        .iter()
        .filter(|d| d.code == "AE-HUD-0301")
        .filter_map(|d| d.span.as_deref())
        .collect();
    assert!(contrast_spans_aaa.contains(&"widget:low_contrast"));
    assert!(contrast_spans_aaa.contains(&"widget:aa_only"));
}

#[test]
fn validator_catches_missing_bindings_safe_area_overlap_touch_targets_nav_and_nine_slice() {
    let mut doc = HudDocument::new("broken_hud");
    doc.initial_data.set_text("bad_type_num", "not_a_number");

    // 1. Missing binding + type mismatch + missing loc key + undefined style class + bad 9-slice.
    let mut bar = WidgetNode::new(
        "hp",
        WidgetKind::ProgressBar {
            binding: DataBinding::ratio("bad_type_num", "missing.max"),
            segments: 0,
            fill_color: Color::rgb(0.9, 0.2, 0.2),
            delayed_ghost: false,
            ghost_delay_s: 0.4,
            ghost_drain_per_sec: 0.5,
            ghost_color: Color::WHITE,
            fill_direction: BarFillDirection::StartToEnd,
            label_template: None,
        },
    );
    bar.style_classes = vec!["nonexistent_class".into()];
    bar.style.nine_slice = Some(NineSliceSpec {
        texture: "T_Bad.png".into(),
        texture_size: [32.0, 32.0],
        borders: Edges::uniform(20.0), // 20 + 20 > 32 -> AE-HUD-0501
        fill_center: true,
        tint: Color::WHITE,
    });
    bar.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    bar.layout.offset = [-150.0, 0.0]; // Escapes safe area -> AE-HUD-0201
    bar.layout.constraints.width = SizeSpec::Fixed(200.0);
    bar.layout.constraints.height = SizeSpec::Fixed(30.0);

    // 2. Tiny touch target button overlapping sibling + missing loc key + broken nav link.
    let mut tiny_btn = WidgetNode::new(
        "tiny_btn",
        WidgetKind::Button {
            text: String::new(),
            loc_key: Some("missing.loc.key".into()),
            icon: None,
            action_id: "go".into(),
        },
    );
    tiny_btn.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    tiny_btn.layout.offset = [200.0, 100.0];
    tiny_btn.layout.constraints.width = SizeSpec::Fixed(24.0); // < 44px -> AE-HUD-0302
    tiny_btn.layout.constraints.height = SizeSpec::Fixed(24.0);
    tiny_btn.nav.right = Some("ghost_widget".into()); // -> AE-HUD-0401

    // 3. Overlapping sibling button with duplicate id? Keep distinct id first, add dup separately.
    let mut overlap_btn = WidgetNode::new(
        "overlap_btn",
        WidgetKind::Button {
            text: "OK".into(),
            loc_key: None,
            icon: None,
            action_id: "ok".into(),
        },
    );
    overlap_btn.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    overlap_btn.layout.offset = [210.0, 105.0]; // Overlaps tiny_btn -> AE-HUD-0202
    overlap_btn.layout.constraints.width = SizeSpec::Fixed(60.0);
    overlap_btn.layout.constraints.height = SizeSpec::Fixed(48.0);

    // 4. Duplicate id + invalid slider bounds.
    let mut bad_slider = WidgetNode::new(
        "overlap_btn", // duplicate -> AE-HUD-0003
        WidgetKind::Slider {
            text: "Bad".into(),
            loc_key: None,
            binding: None,
            min: 10.0,
            max: 5.0, // inverted -> AE-HUD-0203
            step: 1.0,
            default_value: 5.0,
        },
    );
    bad_slider.layout.anchor_preset = Some(AnchorPreset::BottomRight);

    doc.root.children = vec![bar, tiny_btn, overlap_btn, bad_slider];

    let report = validate_hud(
        &doc,
        &doc.initial_data,
        &doc.locale,
        &Viewport::hd_1080p(),
        &ProportionalApproxMeasurer,
        &ValidationOptions::default(),
    );

    assert!(!report.ok);
    for expected in [
        "AE-HUD-0003",
        "AE-HUD-0004",
        "AE-HUD-0101",
        "AE-HUD-0102",
        "AE-HUD-0103",
        "AE-HUD-0201",
        "AE-HUD-0202",
        "AE-HUD-0203",
        "AE-HUD-0302",
        "AE-HUD-0401",
        "AE-HUD-0501",
    ] {
        assert!(
            has_code(&report, expected),
            "expected diagnostic {expected}, got: {report}"
        );
    }

    // Verify invisible hit_padding rescues a small visual button from AE-HUD-0302!
    let mut padded_doc = HudDocument::new("padded_touch");
    let mut small_icon_btn = WidgetNode::new(
        "small_icon_btn",
        WidgetKind::Button {
            text: "X".into(),
            loc_key: None,
            icon: None,
            action_id: "close".into(),
        },
    );
    small_icon_btn.layout.anchor_preset = Some(AnchorPreset::TopRight);
    small_icon_btn.layout.constraints.width = SizeSpec::Fixed(24.0);
    small_icon_btn.layout.constraints.height = SizeSpec::Fixed(24.0);
    small_icon_btn.layout.hit_padding = Edges::uniform(12.0); // 24 + 24 = 48 >= 44!
    padded_doc.root.children = vec![small_icon_btn];

    let pad_report = validate_hud(
        &padded_doc,
        &padded_doc.initial_data,
        &padded_doc.locale,
        &Viewport::hd_1080p(),
        &ProportionalApproxMeasurer,
        &ValidationOptions::default(),
    );
    assert!(
        !has_code(&pad_report, "AE-HUD-0302"),
        "hit_padding should satisfy minimum touch target size"
    );
}

#[test]
fn all_three_sample_huds_validate_cleanly_and_produce_deterministic_snapshots() {
    let samples = [
        (
            "docs/hud/samples/action_hud.json",
            include_str!("../../../docs/hud/samples/action_hud.json"),
        ),
        (
            "docs/hud/samples/racing_hud.json",
            include_str!("../../../docs/hud/samples/racing_hud.json"),
        ),
        (
            "docs/hud/samples/survival_hud.json",
            include_str!("../../../docs/hud/samples/survival_hud.json"),
        ),
    ];

    let viewports = [
        ("1080p", Viewport::new(1920.0, 1080.0)),
        ("720p_handheld", Viewport::new(1280.0, 720.0)),
        ("21x9", Viewport::new(2560.0, 1080.0)),
        ("32x9", Viewport::new(5120.0, 1440.0)),
    ];

    let measurer = ProportionalApproxMeasurer;

    for (path, json) in samples {
        let doc = HudDocument::from_json_str(json, Some(path))
            .unwrap_or_else(|r| panic!("{path} failed to parse:\n{r}"));

        // Verify JSON serialization round-trip preserves structure exactly.
        let re_json = doc.to_json_pretty().unwrap();
        let doc_rt = HudDocument::from_json_str(&re_json, Some(path)).unwrap();
        assert_eq!(doc, doc_rt, "{path} JSON round-trip mismatch");

        for (vp_name, vp) in &viewports {
            let report = validate_hud(
                &doc,
                &doc.initial_data,
                &doc.locale,
                vp,
                &measurer,
                &ValidationOptions {
                    asset_path: Some(path.to_string()),
                    ..Default::default()
                },
            );
            assert!(
                report.ok && report.diagnostics.is_empty(),
                "{path} failed validation at {vp_name}:\n{report}"
            );

            // Render twice from independent runtimes and assert bit-exact snapshot determinism.
            let rt1 = HudRuntime::new(doc.clone());
            let rt2 = HudRuntime::new(doc_rt.clone());
            let (_, dl1) = rt1.layout_and_render(vp, &measurer);
            let (_, dl2) = rt2.layout_and_render(vp, &measurer);

            assert!(dl1.clips_balanced(), "{path} clips unbalanced at {vp_name}");
            assert!(
                !dl1.is_empty(),
                "{path} emitted empty DrawList at {vp_name}"
            );
            assert_eq!(
                dl1.snapshot_digest_fnv1a64(),
                dl2.snapshot_digest_fnv1a64(),
                "{path} snapshot digest non-deterministic at {vp_name}"
            );
            assert_eq!(
                dl1.to_canonical_snapshot_json(),
                dl2.to_canonical_snapshot_json(),
                "{path} canonical JSON snapshot mismatch at {vp_name}"
            );
        }
    }
}

#[test]
fn unreachable_focus_island_emits_ae_hud_0402_and_clips_stay_balanced() {
    let mut doc = HudDocument::new("focus_island_and_clip");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };

    // Two focusable widgets trapped in self-loops so the second is unreachable from the first.
    let mut a = WidgetNode::new(
        "btn_a",
        WidgetKind::Button {
            text: "A".into(),
            loc_key: None,
            icon: None,
            action_id: "a".into(),
        },
    );
    a.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    a.layout.constraints.width = SizeSpec::Fixed(80.0);
    a.layout.constraints.height = SizeSpec::Fixed(48.0);
    a.nav = NavLinks {
        up: Some("btn_a".into()),
        down: Some("btn_a".into()),
        left: Some("btn_a".into()),
        right: Some("btn_a".into()),
        wrap: false,
    };

    let mut clip_box = WidgetNode::new("clip_panel", WidgetKind::Panel);
    clip_box.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    clip_box.layout.offset = [140.0, 0.0];
    clip_box.layout.constraints.width = SizeSpec::Fixed(100.0);
    clip_box.layout.constraints.height = SizeSpec::Fixed(60.0);
    clip_box.layout.clip_children = true;
    clip_box.style.background = Some(Color::rgb(0.08, 0.1, 0.14));

    let mut b = WidgetNode::new(
        "btn_b",
        WidgetKind::Button {
            text: "B".into(),
            loc_key: None,
            icon: None,
            action_id: "b".into(),
        },
    );
    b.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    b.layout.constraints.width = SizeSpec::Fixed(80.0);
    b.layout.constraints.height = SizeSpec::Fixed(48.0);
    clip_box.children = vec![b];

    doc.root.children = vec![a, clip_box];

    let report = validate_hud(
        &doc,
        &doc.initial_data,
        &doc.locale,
        &Viewport::hd_1080p(),
        &ProportionalApproxMeasurer,
        &ValidationOptions::default(),
    );
    assert!(
        has_code(&report, "AE-HUD-0402"),
        "expected AE-HUD-0402 unreachable focus island, got:\n{report}"
    );

    // Verify DrawList has balanced PushClip / PopClip around clip_panel children.
    let rt = HudRuntime::new(doc);
    let (_, dl) = rt.layout_and_render(&Viewport::hd_1080p(), &ProportionalApproxMeasurer);
    assert!(dl.clips_balanced());
    let push_idx = dl
        .commands
        .iter()
        .position(
            |c| matches!(c, DrawCommand::PushClip { widget_id, .. } if widget_id == "clip_panel"),
        )
        .expect("PushClip emitted");
    let pop_idx = dl
        .commands
        .iter()
        .position(|c| matches!(c, DrawCommand::PopClip { widget_id } if widget_id == "clip_panel"))
        .expect("PopClip emitted");
    assert!(push_idx < pop_idx, "PushClip must precede PopClip");
}
