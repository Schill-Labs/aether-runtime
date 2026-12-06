//! Integration tests for responsive layout across aspect ratios, DPI scale modes, safe areas,
//! flex stacks, 2D grids, constraints, custom TextMeasurer, localisation, RTL mirroring, and 9-slice.

use aether_hud::*;

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn layout_correctness_across_aspect_ratios_and_safe_areas() {
    let mut doc = HudDocument::new("aspect_test");
    doc.scale_mode = ScaleMode::ScaleWithScreenSize {
        reference: [1920.0, 1080.0],
        match_mode: MatchMode::ShortestSide,
    };
    doc.aspect_mode = AspectMode::ClampAspect {
        min_aspect: 1.333,
        max_aspect: 2.388,
    };
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::ConsoleTitleSafe,
    };

    let mut tl = WidgetNode::new("tl_badge", WidgetKind::Panel);
    tl.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    tl.layout.constraints.width = SizeSpec::Fixed(200.0);
    tl.layout.constraints.height = SizeSpec::Fixed(60.0);

    let mut br = WidgetNode::new("br_badge", WidgetKind::Panel);
    br.layout.anchor_preset = Some(AnchorPreset::BottomRight);
    br.layout.constraints.width = SizeSpec::Fixed(200.0);
    br.layout.constraints.height = SizeSpec::Fixed(60.0);

    let mut center = WidgetNode::new(
        "center_reticle",
        WidgetKind::Crosshair {
            style: CrosshairStyle::Cross,
            base_gap: 6.0,
            max_spread_px: 12.0,
            arm_length: 8.0,
            thickness: 2.0,
            center_dot: true,
            spread_binding: None,
            hit_marker_binding: None,
            hit_marker_color: Color::WHITE,
        },
    );
    center.layout.anchor_preset = Some(AnchorPreset::Center);

    doc.root.children = vec![tl, br, center];
    let rt = HudRuntime::new(doc);
    let measurer = ProportionalApproxMeasurer;

    let cases = [
        ("16:9 1080p", Viewport::new(1920.0, 1080.0)),
        ("16:9 720p handheld", Viewport::new(1280.0, 720.0)),
        ("21:9 ultrawide", Viewport::new(2560.0, 1080.0)),
        ("32:9 super-ultrawide", Viewport::new(5120.0, 1440.0)),
        ("4:3 classic", Viewport::new(1600.0, 1200.0)),
        ("9:16 portrait", Viewport::new(1080.0, 1920.0)),
    ];

    for (label, vp) in cases {
        let layout = rt.compute_layout(&vp, &measurer);
        let safe = layout.viewport.safe_rect;
        let tl_r = layout.get("tl_badge").unwrap().rect;
        let br_r = layout.get("br_badge").unwrap().rect;
        let c_r = layout.get("center_reticle").unwrap().rect;

        assert!(
            tl_r.is_within(safe, 0.05),
            "{label}: tl_badge {tl_r:?} escaped safe_rect {safe:?}"
        );
        assert!(
            br_r.is_within(safe, 0.05),
            "{label}: br_badge {br_r:?} escaped safe_rect {safe:?}"
        );
        assert!(
            approx(tl_r.x, safe.x, 0.05) && approx(tl_r.y, safe.y, 0.05),
            "{label}: tl_badge not pinned to safe top-left"
        );
        assert!(
            approx(br_r.right(), safe.right(), 0.05) && approx(br_r.bottom(), safe.bottom(), 0.05),
            "{label}: br_badge not pinned to safe bottom-right"
        );
        let [scx, scy] = safe.center();
        let [ccx, ccy] = c_r.center();
        assert!(
            approx(ccx, scx, 0.1) && approx(ccy, scy, 0.1),
            "{label}: center_reticle not centered"
        );
    }

    // Verify 32:9 super-ultrawide specifically clamped canvas_rect aspect to <= 2.388.
    let ultra = rt.compute_layout(&Viewport::new(5120.0, 1440.0), &measurer);
    let canvas_ar = ultra.viewport.canvas_rect.w / ultra.viewport.canvas_rect.h;
    assert!(
        approx(canvas_ar, 2.388, 0.01),
        "expected 32:9 canvas aspect clamped to 2.388, got {canvas_ar}"
    );
    assert!(ultra.viewport.canvas_rect.x > 100.0);
}

#[test]
fn dpi_curve_and_hardware_notch_insets_merge() {
    let scale = ScaleMode::DpiCurve {
        points: vec![[720.0, 0.75], [1080.0, 1.0], [2160.0, 2.0]],
    };
    assert!(approx(
        scale.compute_scale(&Viewport::new(1280.0, 720.0)),
        0.75,
        1e-4
    ));
    assert!(approx(
        scale.compute_scale(&Viewport::new(1920.0, 1080.0)),
        1.0,
        1e-4
    ));
    assert!(approx(
        scale.compute_scale(&Viewport::new(2560.0, 1440.0)),
        1.3333,
        1e-3
    ));
    assert!(approx(
        scale.compute_scale(&Viewport::new(3840.0, 2160.0)),
        2.0,
        1e-4
    ));

    // Hardware notch on left (120px) overrides smaller 5% safe margin (96px at 1920w).
    let mut vp = Viewport::new(1920.0, 1080.0);
    vp.safe_insets = Edges::new(0.0, 0.0, 0.0, 120.0);
    let resolved = vp.resolve(
        &scale,
        AspectMode::Stretch,
        SafeAreaConfig::Preset {
            preset: SafeAreaPreset::ConsoleTitleSafe,
        },
        TextDirection::Ltr,
    );
    assert!(approx(resolved.safe_rect.x, 120.0, 1e-3));
    assert!(approx(resolved.safe_rect.y, 54.0, 1e-3)); // 5% of 1080
}

#[test]
fn flex_stack_grow_shrink_justify_and_wrap() {
    let mut doc = HudDocument::new("flex_test");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };

    let mut row = WidgetNode::new("row", WidgetKind::Panel);
    row.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    row.layout.constraints.width = SizeSpec::Fixed(400.0);
    row.layout.constraints.height = SizeSpec::Fixed(100.0);
    row.layout.children_layout = LayoutMode::Stack(StackLayout {
        direction: Axis::Horizontal,
        justify: Justify::Start,
        align: Align::Center,
        gap: 10.0,
        wrap: false,
        wrap_gap: 0.0,
    });

    let mut a = WidgetNode::new("a", WidgetKind::Panel);
    a.layout.constraints.width = SizeSpec::Fixed(80.0);
    a.layout.constraints.height = SizeSpec::Fixed(40.0);

    let mut b = WidgetNode::new("b", WidgetKind::Panel);
    b.layout.constraints.width = SizeSpec::Fixed(100.0);
    b.layout.constraints.height = SizeSpec::Fixed(60.0);
    b.layout.flex_grow = 1.0;

    let mut c = WidgetNode::new("c", WidgetKind::Panel);
    c.layout.constraints.width = SizeSpec::Fixed(100.0);
    c.layout.constraints.height = SizeSpec::Fixed(40.0);
    c.layout.flex_grow = 2.0;

    row.children = vec![a, b, c];

    // Wrapped stack test: 3 items of 150px each inside 340px width -> 2 on row 1, 1 on row 2.
    let mut wrap_box = WidgetNode::new("wrap_box", WidgetKind::Panel);
    wrap_box.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    wrap_box.layout.offset = [0.0, 140.0];
    wrap_box.layout.constraints.width = SizeSpec::Fixed(340.0);
    wrap_box.layout.constraints.height = SizeSpec::Fixed(200.0);
    wrap_box.layout.children_layout = LayoutMode::Stack(StackLayout {
        direction: Axis::Horizontal,
        gap: 10.0,
        wrap: true,
        wrap_gap: 12.0,
        ..Default::default()
    });
    for i in 0..3 {
        let mut item = WidgetNode::new(format!("w{i}"), WidgetKind::Panel);
        item.layout.constraints.width = SizeSpec::Fixed(150.0);
        item.layout.constraints.height = SizeSpec::Fixed(40.0);
        wrap_box.children.push(item);
    }

    doc.root.children = vec![row, wrap_box];
    let rt = HudRuntime::new(doc);
    let layout = rt.compute_layout(&Viewport::hd_1080p(), &MonospaceTextMeasurer::default());

    // Free space = 400 - (80+100+100) - 2*10 = 100. b gets +33.33, c gets +66.67.
    let ra = layout.get("a").unwrap().rect;
    let rb = layout.get("b").unwrap().rect;
    let rc = layout.get("c").unwrap().rect;
    assert!(approx(ra.w, 80.0, 0.1));
    assert!(approx(rb.w, 133.33, 0.2));
    assert!(approx(rc.w, 166.67, 0.2));
    assert!(approx(ra.y, 30.0, 0.1)); // Centered in 100h -> (100-40)/2 = 30
    assert!(approx(rc.right(), 400.0, 0.2));

    let w0 = layout.get("w0").unwrap().rect;
    let w1 = layout.get("w1").unwrap().rect;
    let w2 = layout.get("w2").unwrap().rect;
    assert!(approx(w0.y, w1.y, 0.1));
    assert!(w2.y > w0.bottom() + 10.0, "w2 should wrap onto second row");
}

#[test]
fn grid_layout_tracks_and_spans() {
    let mut doc = HudDocument::new("grid_test");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };

    let mut grid = WidgetNode::new("grid", WidgetKind::Panel);
    grid.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    grid.layout.constraints.width = SizeSpec::Fixed(420.0);
    grid.layout.constraints.height = SizeSpec::Fixed(200.0);
    grid.layout.children_layout = LayoutMode::Grid(GridLayout {
        column_tracks: vec![
            TrackSize::Fixed(100.0),
            TrackSize::Fraction(1.0),
            TrackSize::Fraction(2.0),
        ],
        columns: 3,
        row_size: TrackSize::Fixed(50.0),
        col_gap: 10.0,
        row_gap: 10.0,
    });

    let mut header = WidgetNode::new("header", WidgetKind::Panel);
    header.layout.col_span = 3;
    let left = WidgetNode::new("left", WidgetKind::Panel);
    let mid = WidgetNode::new("mid", WidgetKind::Panel);
    let right = WidgetNode::new("right", WidgetKind::Panel);

    grid.children = vec![header, left, mid, right];
    doc.root.children = vec![grid];

    let rt = HudRuntime::new(doc);
    let layout = rt.compute_layout(&Viewport::hd_1080p(), &MonospaceTextMeasurer::default());

    // Remaining width for fr tracks = 420 - 100 - 20 = 300 -> 1fr = 100, 2fr = 200.
    assert!(approx(layout.get("header").unwrap().rect.w, 420.0, 0.1));
    assert!(approx(layout.get("left").unwrap().rect.w, 100.0, 0.1));
    assert!(approx(layout.get("mid").unwrap().rect.w, 100.0, 0.1));
    assert!(approx(layout.get("right").unwrap().rect.w, 200.0, 0.1));
    assert!(approx(layout.get("left").unwrap().rect.y, 60.0, 0.1));
}

#[test]
fn rtl_mirroring_anchors_stack_bar_and_opt_out() {
    let mut doc = HudDocument::new("rtl_test");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };
    doc.locale.insert("en-US", "lbl.hp", "Health");
    doc.locale.insert("ar-SA", "lbl.hp", "الصحة");
    doc.initial_data.set_f64("hp", 25.0);
    doc.initial_data.set_f64("hp_max", 100.0);

    let mut panel = WidgetNode::new("corner_panel", WidgetKind::Panel);
    panel.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    panel.layout.offset = [20.0, 20.0];
    panel.layout.constraints.width = SizeSpec::Fixed(300.0);
    panel.layout.constraints.height = SizeSpec::Fixed(60.0);
    panel.layout.children_layout = LayoutMode::Stack(StackLayout {
        direction: Axis::Horizontal,
        gap: 10.0,
        ..Default::default()
    });

    let mut first = WidgetNode::new("first", WidgetKind::Panel);
    first.layout.constraints.width = SizeSpec::Fixed(80.0);
    first.layout.constraints.height = SizeSpec::Fixed(40.0);

    let mut bar = WidgetNode::new(
        "hp_bar",
        WidgetKind::ProgressBar {
            binding: DataBinding::ratio("hp", "hp_max"),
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
    bar.layout.constraints.width = SizeSpec::Fixed(200.0);
    bar.layout.constraints.height = SizeSpec::Fixed(40.0);

    panel.children = vec![first, bar];

    // Crosshair opts OUT of RTL mirroring.
    let mut non_mirror = WidgetNode::new("fixed_icon", WidgetKind::Panel);
    non_mirror.layout.anchor_preset = Some(AnchorPreset::TopLeft);
    non_mirror.layout.offset = [10.0, 200.0];
    non_mirror.layout.constraints.width = SizeSpec::Fixed(40.0);
    non_mirror.layout.constraints.height = SizeSpec::Fixed(40.0);
    non_mirror.layout.mirror_in_rtl = false;

    doc.root.children = vec![panel, non_mirror];

    let mut rt = HudRuntime::new(doc);
    let vp = Viewport::hd_1080p();
    let m = ProportionalApproxMeasurer;

    let (ltr_layout, _) = rt.layout_and_render(&vp, &m);
    assert!(approx(
        ltr_layout.get("corner_panel").unwrap().rect.x,
        20.0,
        0.1
    ));
    assert!(ltr_layout.get("first").unwrap().rect.x < ltr_layout.get("hp_bar").unwrap().rect.x);

    // Switch to Arabic RTL locale!
    rt.locale.set_locale("ar-SA");
    let (rtl_layout, rtl_dl) = rt.layout_and_render(&vp, &m);

    // Corner panel mirrors to top-right (1920 - 20 - 300 = 1600).
    assert!(approx(
        rtl_layout.get("corner_panel").unwrap().rect.x,
        1600.0,
        0.1
    ));
    // Horizontal stack reverses order: `first` is now to the right of `hp_bar`.
    assert!(rtl_layout.get("first").unwrap().rect.x > rtl_layout.get("hp_bar").unwrap().rect.x);
    // Opt-out widget stays on left at x=10!
    assert!(approx(
        rtl_layout.get("fixed_icon").unwrap().rect.x,
        10.0,
        0.1
    ));

    // Progress bar fills right-to-left in RTL!
    let bar_rect = rtl_layout.get("hp_bar").unwrap().content_rect;
    let fill_cmd = rtl_dl.commands.iter().find_map(|c| match c {
        DrawCommand::Rect {
            widget_id, rect, ..
        } if widget_id == "hp_bar" => Some(*rect),
        _ => None,
    });
    let fr = fill_cmd.expect("hp_bar fill rect emitted");
    assert!(approx(fr.w, 50.0, 0.1));
    assert!(
        approx(fr.right(), bar_rect.right(), 0.1),
        "RTL progress bar should anchor fill on right edge"
    );
    assert_eq!(detect_text_direction("الصحة"), TextDirection::Rtl);
    assert_eq!(detect_text_direction("Health"), TextDirection::Ltr);
}

#[test]
fn custom_text_measurer_trait_and_nine_slice_clamping() {
    struct FixedGlyphMeasurer;
    impl TextMeasurer for FixedGlyphMeasurer {
        fn measure(&self, text: &str, font: &FontSpec, _max_width: Option<f32>) -> TextMetrics {
            let w = text.chars().count() as f32 * 10.0;
            let h = font.size * 1.5;
            TextMetrics {
                width: w,
                height: h,
                line_count: 1,
                baseline: font.size,
                lines: vec![TextLineMetric {
                    text: text.to_string(),
                    width: w,
                }],
            }
        }
    }

    let mut doc = HudDocument::new("text_and_9slice");
    doc.safe_area = SafeAreaConfig::Preset {
        preset: SafeAreaPreset::None,
    };
    let mut lbl = WidgetNode::new(
        "auto_lbl",
        WidgetKind::Label {
            text: "AETHER".to_string(),
            loc_key: None,
            binding: None,
            wrap: false,
        },
    );
    lbl.layout.constraints.width = SizeSpec::Auto;
    lbl.layout.constraints.height = SizeSpec::Auto;
    lbl.style.font = Some(FontSpec::new("Test", 20.0, FontWeight::Regular));
    doc.root.children = vec![lbl];

    let rt = HudRuntime::new(doc);
    let layout = rt.compute_layout(&Viewport::hd_1080p(), &FixedGlyphMeasurer);
    let r = layout.get("auto_lbl").unwrap().rect;
    assert!(approx(r.w, 60.0, 0.1));
    assert!(approx(r.h, 30.0, 0.1));

    // 9-slice expansion: normal (9 patches), hollow (8 patches), and clamped tiny rect (4 corners, no inversion).
    let spec = NineSliceSpec {
        texture: "textures/T_Hud_Frame.png".to_string(),
        texture_size: [128.0, 128.0],
        borders: Edges::uniform(24.0),
        fill_center: true,
        tint: Color::WHITE,
    };
    let full = compute_nine_slice_patches(Rect::new(0.0, 0.0, 200.0, 100.0), &spec);
    assert_eq!(full.len(), 9);
    assert!(approx(full[0].rect.w, 24.0, 1e-4));
    assert!(approx(full[4].rect.w, 152.0, 1e-4)); // center = 200 - 48
    assert!(approx(full[4].rect.h, 52.0, 1e-4)); // center = 100 - 48

    let mut hollow = spec.clone();
    hollow.fill_center = false;
    assert_eq!(
        compute_nine_slice_patches(Rect::new(0.0, 0.0, 200.0, 100.0), &hollow).len(),
        8
    );

    // Target smaller than left+right (30 < 48) scales corners proportionally to 15px each, zero overlap.
    let tiny = compute_nine_slice_patches(Rect::new(10.0, 20.0, 30.0, 20.0), &spec);
    assert_eq!(tiny.len(), 4);
    for p in &tiny {
        assert!(p.rect.w > 0.0 && p.rect.h > 0.0);
        assert!(p.rect.is_within(Rect::new(10.0, 20.0, 30.0, 20.0), 1e-3));
    }
}
