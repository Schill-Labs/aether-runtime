//! Static & layout-aware HUD validator emitting coded `aether-diag` (`AE-HUD-*`) reports.
//!
//! Checks schema version, duplicate widget IDs, style/theme references, data binding presence and
//! types, localisation keys, non-finite layout numbers, safe-area violations, sibling overlaps,
//! WCAG 2.1 contrast ratios (AA/AAA), minimum touch target sizes, 9-slice integrity, and gamepad
//! focus navigation graph reachability.

use std::collections::{BTreeMap, BTreeSet};

use aether_diag::{codes, Diagnostic, Report};

use crate::binding::DataStore;
use crate::document::{HudDocument, HUD_SCHEMA, HUD_SCHEMA_VERSION};
use crate::interaction::{FocusGraph, FocusNode};
use crate::layout::{compute_layout, LayoutContext, LayoutResult};
use crate::state_machine::{WidgetState, WidgetStateMap};
use crate::text::{LocTable, TextMeasurer};
use crate::types::{Color, Viewport};
use crate::widgets::{WidgetKind, WidgetNode};

/// WCAG 2.1 conformance target for contrast validation (`AE-HUD-0301`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WcagLevel {
    /// WCAG 2.1 Level AA (`4.5:1` normal text, `3.0:1` large text >= 24px or >= 18.66px bold / UI).
    #[default]
    Aa,
    /// WCAG 2.1 Level AAA (`7.0:1` normal text, `4.5:1` large text, `3.0:1` UI components).
    Aaa,
}

impl WcagLevel {
    /// Required minimum contrast ratio for text of the given `is_large` classification.
    #[inline]
    pub const fn text_threshold(self, is_large: bool) -> f32 {
        match (self, is_large) {
            (Self::Aa, false) => 4.5,
            (Self::Aa, true) => 3.0,
            (Self::Aaa, false) => 7.0,
            (Self::Aaa, true) => 4.5,
        }
    }

    /// Required minimum contrast ratio for non-text UI indicators (WCAG 1.4.11).
    #[inline]
    pub const fn ui_component_threshold(self) -> f32 {
        3.0
    }
}

/// Configurable thresholds for [`validate_hud`].
#[derive(Clone, Debug)]
pub struct ValidationOptions {
    /// Optional asset path stamped onto emitted diagnostics.
    pub asset_path: Option<String>,
    /// WCAG contrast conformance level (default `AA`).
    pub wcag_level: WcagLevel,
    /// Minimum interactive touch/hit target dimension in logical pixels.
    ///
    /// Default `44.0` px (WCAG 2.5.5 Enhanced / Apple HIG / Xbox Accessibility Guidelines).
    /// Set to `24.0` for WCAG 2.5.8 Minimum compliance.
    pub min_touch_target_px: f32,
    /// Check all declared data bindings exist in the provided [`DataStore`] (default `true`).
    pub check_bindings: bool,
    /// Check all declared localisation keys exist in the active locale table (default `true`).
    pub check_locale: bool,
    /// Check interactive / critical sibling widgets for overlapping bounds (default `true`).
    pub check_overlap: bool,
    /// Check focus navigation graph targets and reachability (default `true`).
    pub check_focus_graph: bool,
    /// Assumed backdrop behind translucent or unbacked HUD text when theme omits `assumed_world_backdrop`.
    pub fallback_world_backdrop: Color,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self {
            asset_path: None,
            wcag_level: WcagLevel::Aa,
            min_touch_target_px: 44.0,
            check_bindings: true,
            check_locale: true,
            check_overlap: true,
            check_focus_graph: true,
            fallback_world_backdrop: Color::rgba(0.08, 0.10, 0.14, 1.0),
        }
    }
}

/// Validate `doc` against `store`, `locale`, and `viewport`, producing a coded `aether-diag` [`Report`].
pub fn validate_hud(
    doc: &HudDocument,
    store: &DataStore,
    locale: &LocTable,
    viewport: &Viewport,
    measurer: &dyn TextMeasurer,
    opts: &ValidationOptions,
) -> Report {
    let mut diagnostics = Vec::new();
    let asset = opts.asset_path.as_deref();

    let stamp = |mut d: Diagnostic, span: Option<String>| -> Diagnostic {
        if let Some(a) = asset {
            d = d.with_asset(a);
        }
        if let Some(s) = span {
            d = d.with_span(s);
        }
        d
    };

    // 1. Schema version check (AE-HUD-0002).
    if doc.schema != HUD_SCHEMA
        || doc.schema_version == 0
        || doc.schema_version > HUD_SCHEMA_VERSION
    {
        diagnostics.push(stamp(
            Diagnostic::new(
                &codes::HUD_UNSUPPORTED_VERSION,
                format!(
                    "HUD document schema '{}' v{} is unsupported (expected '{}' v1)",
                    doc.schema, doc.schema_version, HUD_SCHEMA
                ),
            ),
            Some("schema".to_string()),
        ));
    }

    // 2. Tree walk: duplicate IDs, non-finite layout, style refs, bindings, loc keys, 9-slice.
    let mut seen_ids = BTreeSet::new();
    let mut focusable_ids = BTreeSet::new();
    let mut all_widgets: Vec<(&WidgetNode, Option<&str>)> = Vec::new();

    doc.root.visit(&mut |node, parent| {
        if !seen_ids.insert(node.id.clone()) {
            diagnostics.push(stamp(
                Diagnostic::new(
                    &codes::HUD_DUPLICATE_ID,
                    format!("duplicate widget id '{}'", node.id),
                ),
                Some(format!("widget:{}", node.id)),
            ));
        }
        if node.focusable {
            focusable_ids.insert(node.id.clone());
        }
        all_widgets.push((node, parent));
    });

    for &(node, _) in &all_widgets {
        let span = Some(format!("widget:{}", node.id));

        // Non-finite / negative layout sanity (AE-HUD-0203).
        if let Some(reason) = check_layout_sanity(node) {
            diagnostics.push(stamp(
                Diagnostic::new(
                    &codes::HUD_NON_FINITE_LAYOUT,
                    format!("widget '{}' has invalid layout: {reason}", node.id),
                ),
                span.clone(),
            ));
        }

        // Style classes & theme token references (AE-HUD-0004).
        for cls in &node.style_classes {
            if !doc.theme.classes.contains_key(cls) {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_INVALID_STYLE_REF,
                        format!(
                            "widget '{}' references undefined style class '{cls}'",
                            node.id
                        ),
                    ),
                    span.clone(),
                ));
            }
        }
        for missing_tok in doc.theme.missing_tokens(&node.style) {
            diagnostics.push(stamp(
                Diagnostic::new(
                    &codes::HUD_INVALID_STYLE_REF,
                    format!(
                        "widget '{}' references undefined theme token '{missing_tok}'",
                        node.id
                    ),
                ),
                span.clone(),
            ));
        }

        // 9-slice validation (AE-HUD-0501).
        if let Some(ns) = &node.style.nine_slice {
            if !ns.is_valid() {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_BAD_NINE_SLICE,
                        format!(
                            "widget '{}' has invalid 9-slice borders or texture_size {:?}",
                            node.id, ns.texture_size
                        ),
                    ),
                    span.clone(),
                ));
            }
        }

        // Data bindings (AE-HUD-0101 / AE-HUD-0102).
        if opts.check_bindings {
            for (path, expected) in node.declared_bindings() {
                match store.get(&path) {
                    None => {
                        diagnostics.push(stamp(
                            Diagnostic::new(
                                &codes::HUD_MISSING_BINDING,
                                format!("widget '{}' binds to missing data path '{path}'", node.id),
                            )
                            .with_fix_args(serde_json::json!({
                                "widget_id": node.id,
                                "path": path,
                                "expected_type": expected,
                            })),
                            span.clone(),
                        ));
                    }
                    Some(val) if !val.matches_expected(expected) => {
                        diagnostics.push(stamp(
                            Diagnostic::new(
                                &codes::HUD_BINDING_TYPE_MISMATCH,
                                format!(
                                    "widget '{}' binding '{path}' expected {:?} but found {:?}",
                                    node.id, expected, val
                                ),
                            ),
                            span.clone(),
                        ));
                    }
                    Some(_) => {}
                }
            }
            // Also validate `{path}` template tokens on Labels and ProgressBar overlay templates.
            for tpl_path in collect_template_paths(node) {
                if !store.contains(&tpl_path) {
                    diagnostics.push(stamp(
                        Diagnostic::new(
                            &codes::HUD_MISSING_BINDING,
                            format!(
                                "widget '{}' text template references missing path '{tpl_path}'",
                                node.id
                            ),
                        )
                        .with_fix_args(serde_json::json!({
                            "widget_id": node.id,
                            "path": tpl_path,
                        })),
                        span.clone(),
                    ));
                }
            }
        }

        // Localisation keys (AE-HUD-0103).
        if opts.check_locale {
            for key in node.declared_loc_keys() {
                if locale.get(&key).is_none() {
                    diagnostics.push(stamp(
                        Diagnostic::new(
                            &codes::HUD_MISSING_LOC_KEY,
                            format!(
                                "widget '{}' references missing locale key '{key}' for '{}'",
                                node.id, locale.active_locale
                            ),
                        )
                        .with_fix_args(serde_json::json!({
                            "locale": locale.active_locale,
                            "key": key,
                        })),
                        span.clone(),
                    ));
                }
            }
        }
    }

    // 3. Layout pass for spatial, safe-area, overlap, touch-target, WCAG contrast, and focus checks.
    let states = WidgetStateMap::default();
    let ctx = LayoutContext {
        theme: &doc.theme,
        locale,
        store,
        states: &states,
        measurer,
    };
    let layout = compute_layout(doc, viewport, &ctx);

    let world_bg = doc
        .theme
        .assumed_world_backdrop
        .unwrap_or(opts.fallback_world_backdrop);

    // Precompute effective opaque backdrop per node by walking top-down.
    let mut effective_bg: BTreeMap<String, Color> = BTreeMap::new();
    compute_effective_backdrops(&doc.root, world_bg, &doc.theme, &mut effective_bg);

    for &(node, _) in &all_widgets {
        let Some(cn) = layout.get(&node.id) else {
            continue;
        };
        if !cn.visible {
            continue;
        }
        let span = Some(format!("widget:{}", node.id));

        // Safe-area violation check (AE-HUD-0201) for non-root widgets opting into safe area.
        if cn.depth > 0
            && node.layout.respect_safe_area
            && cn.rect.w > 0.0
            && cn.rect.h > 0.0
            && !cn.rect.is_within(layout.viewport.safe_rect, 0.5)
        {
            let clamped = cn.rect.clamp_within(layout.viewport.safe_rect);
            diagnostics.push(stamp(
                Diagnostic::new(
                    &codes::HUD_SAFE_AREA_VIOLATION,
                    format!(
                        "widget '{}' rect ({:.1},{:.1},{:.1}x{:.1}) extends outside safe area ({:.1},{:.1},{:.1}x{:.1})",
                        node.id,
                        cn.rect.x,
                        cn.rect.y,
                        cn.rect.w,
                        cn.rect.h,
                        layout.viewport.safe_rect.x,
                        layout.viewport.safe_rect.y,
                        layout.viewport.safe_rect.w,
                        layout.viewport.safe_rect.h,
                    ),
                )
                .with_fix_args(serde_json::json!({
                    "widget_id": node.id,
                    "suggested_delta": [clamped.x - cn.rect.x, clamped.y - cn.rect.y],
                })),
                span.clone(),
            ));
        }

        // WCAG 2.1 contrast check (AE-HUD-0301).
        let style = doc
            .theme
            .resolve_style(&node.style_classes, &node.style, &WidgetState::Normal);
        let backdrop = effective_bg.get(&node.id).copied().unwrap_or(world_bg);

        if widget_displays_text(node) {
            let fg = style.foreground.mul_alpha(style.opacity);
            let ratio = fg.contrast_ratio(backdrop);
            let min_ratio = opts
                .wcag_level
                .text_threshold(style.font.is_wcag_large_text());
            if ratio + 1e-3 < min_ratio {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_WCAG_CONTRAST,
                        format!(
                            "widget '{}' text contrast {:.2}:1 is below WCAG {:?} minimum {:.1}:1",
                            node.id, ratio, opts.wcag_level, min_ratio
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_id": node.id,
                        "measured_ratio": (ratio * 100.0).round() / 100.0,
                        "required_ratio": min_ratio,
                    })),
                    span.clone(),
                ));
            }
        }

        if let WidgetKind::ProgressBar { fill_color, .. } = &node.kind {
            let ratio = fill_color.mul_alpha(style.opacity).contrast_ratio(backdrop);
            let min_ratio = opts.wcag_level.ui_component_threshold();
            if ratio + 1e-3 < min_ratio {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_WCAG_CONTRAST,
                        format!(
                            "progress bar '{}' fill contrast {:.2}:1 is below WCAG 1.4.11 minimum {:.1}:1",
                            node.id, ratio, min_ratio
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_id": node.id,
                        "measured_ratio": (ratio * 100.0).round() / 100.0,
                        "required_ratio": min_ratio,
                    })),
                    span.clone(),
                ));
            }
        }

        // Minimum touch target check (AE-HUD-0302).
        if node.is_interactive() && node.enabled {
            let (check_w, check_h) = match &node.kind {
                WidgetKind::InventoryGrid { slot_size, .. } => (*slot_size, *slot_size),
                _ => (cn.hit_rect.w, cn.hit_rect.h),
            };
            if check_w + 1e-3 < opts.min_touch_target_px
                || check_h + 1e-3 < opts.min_touch_target_px
            {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_TINY_TOUCH_TARGET,
                        format!(
                            "interactive widget '{}' hit target {:.1}x{:.1}px is smaller than {:.0}x{:.0}px minimum",
                            node.id, check_w, check_h, opts.min_touch_target_px, opts.min_touch_target_px
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_id": node.id,
                        "current_size": [check_w, check_h],
                        "min_size": opts.min_touch_target_px,
                    })),
                    span.clone(),
                ));
            }
        }
    }

    // 4. Sibling overlap detection (AE-HUD-0202).
    if opts.check_overlap {
        check_sibling_overlaps(&doc.root, &layout, &stamp, &mut diagnostics);
    }

    // 5. Focus navigation graph validation (AE-HUD-0401 broken links, AE-HUD-0402 unreachable islands).
    if opts.check_focus_graph {
        validate_focus_graph(
            &all_widgets,
            &focusable_ids,
            &layout,
            &stamp,
            &mut diagnostics,
        );
    }

    Report::from_diagnostics(diagnostics)
}

fn check_layout_sanity(node: &WidgetNode) -> Option<String> {
    let l = &node.layout;
    if !l.offset[0].is_finite() || !l.offset[1].is_finite() {
        return Some("non-finite offset".to_string());
    }
    if !l.margin.is_finite() || !l.hit_padding.is_finite() {
        return Some("non-finite margin or hit_padding".to_string());
    }
    if let Some(a) = l.anchors {
        if !a.is_finite() {
            return Some("non-finite anchors".to_string());
        }
    }
    if let Some(p) = l.pivot {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Some("non-finite pivot".to_string());
        }
    }
    let c = l.constraints;
    for (name, val) in [
        ("min_width", c.min_width),
        ("max_width", c.max_width),
        ("min_height", c.min_height),
        ("max_height", c.max_height),
        ("aspect_ratio", c.aspect_ratio),
    ] {
        if let Some(v) = val {
            if !v.is_finite() || v < 0.0 {
                return Some(format!("{name} must be finite and non-negative"));
            }
        }
    }
    if let (Some(lo), Some(hi)) = (c.min_width, c.max_width) {
        if lo > hi {
            return Some("min_width exceeds max_width".to_string());
        }
    }
    if let (Some(lo), Some(hi)) = (c.min_height, c.max_height) {
        if lo > hi {
            return Some("min_height exceeds max_height".to_string());
        }
    }
    if let crate::widgets::SizeSpec::Fixed(v) | crate::widgets::SizeSpec::Percent(v) = c.width {
        if !v.is_finite() || v < 0.0 {
            return Some("width spec must be finite and non-negative".to_string());
        }
    }
    if let crate::widgets::SizeSpec::Fixed(v) | crate::widgets::SizeSpec::Percent(v) = c.height {
        if !v.is_finite() || v < 0.0 {
            return Some("height spec must be finite and non-negative".to_string());
        }
    }
    match &node.kind {
        WidgetKind::Slider { min, max, step, .. } => {
            if !min.is_finite() || !max.is_finite() || *min >= *max || *step <= 0.0 {
                return Some("slider requires finite min < max and step > 0".to_string());
            }
        }
        WidgetKind::RadialMenu {
            inner_radius,
            outer_radius,
            ..
        } => {
            if !inner_radius.is_finite()
                || !outer_radius.is_finite()
                || *inner_radius < 0.0
                || *outer_radius <= *inner_radius
            {
                return Some("radial menu requires 0 <= inner_radius < outer_radius".to_string());
            }
        }
        WidgetKind::InventoryGrid {
            cols,
            rows,
            slot_size,
            ..
        } if *cols == 0 || *rows == 0 || !slot_size.is_finite() || *slot_size <= 0.0 => {
            return Some("inventory grid requires cols > 0, rows > 0, slot_size > 0".to_string());
        }
        _ => {}
    }
    None
}

fn collect_template_paths(node: &WidgetNode) -> Vec<String> {
    let mut templates = Vec::new();
    match &node.kind {
        WidgetKind::Label { text, .. } if text.contains('{') => templates.push(text.as_str()),
        WidgetKind::ProgressBar {
            label_template: Some(tpl),
            ..
        } => templates.push(tpl.as_str()),
        _ => {}
    }
    let mut paths = Vec::new();
    for tpl in templates {
        let bytes = tpl.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    i += 2;
                    continue;
                }
                if let Some(rel) = tpl[i + 1..].find('}') {
                    let token = &tpl[i + 1..i + 1 + rel];
                    let path = token.split(':').next().unwrap_or(token).trim();
                    if !path.is_empty() {
                        paths.push(path.to_string());
                    }
                    i += rel + 2;
                    continue;
                }
            }
            i += 1;
        }
    }
    paths
}

fn compute_effective_backdrops(
    node: &WidgetNode,
    parent_bg: Color,
    theme: &crate::theme::ThemeSheet,
    out: &mut BTreeMap<String, Color>,
) {
    let style = theme.resolve_style(&node.style_classes, &node.style, &WidgetState::Normal);
    let bg = style
        .background
        .mul_alpha(style.opacity)
        .composite_over(parent_bg);
    out.insert(node.id.clone(), bg);
    for child in &node.children {
        compute_effective_backdrops(child, bg, theme, out);
    }
}

fn widget_displays_text(node: &WidgetNode) -> bool {
    match &node.kind {
        WidgetKind::Label { .. }
        | WidgetKind::Button { .. }
        | WidgetKind::Toggle { .. }
        | WidgetKind::Slider { .. }
        | WidgetKind::Tooltip { .. }
        | WidgetKind::DialogSubtitle { .. }
        | WidgetKind::NotificationToast { .. } => true,
        WidgetKind::ProgressBar { label_template, .. } => label_template.is_some(),
        _ => false,
    }
}

fn is_overlap_checked_widget(node: &WidgetNode) -> bool {
    // Exclude purely floating overlays (Crosshair, DamageNumbers, Tooltip, RadialMenu) from
    // static overlap warnings since they intentionally overlay the HUD.
    !matches!(
        node.kind,
        WidgetKind::Crosshair { .. }
            | WidgetKind::DamageNumbers { .. }
            | WidgetKind::Tooltip { .. }
            | WidgetKind::RadialMenu { .. }
    )
}

fn check_sibling_overlaps(
    parent: &WidgetNode,
    layout: &LayoutResult,
    stamp: &impl Fn(Diagnostic, Option<String>) -> Diagnostic,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let children: Vec<&WidgetNode> = parent
        .children
        .iter()
        .filter(|c| {
            is_overlap_checked_widget(c)
                && layout
                    .get(&c.id)
                    .is_some_and(|cn| cn.visible && cn.rect.area() > 1.0)
        })
        .collect();

    for i in 0..children.len() {
        for j in (i + 1)..children.len() {
            let a = children[i];
            let b = children[j];
            // Different z-index layers intentionally stack over each other.
            if a.layout.z_index != b.layout.z_index {
                continue;
            }
            let ra = layout.get(&a.id).unwrap().rect;
            let rb = layout.get(&b.id).unwrap().rect;
            if ra.overlaps(rb, 1.0) {
                let inter = ra.intersection(rb).unwrap();
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_OVERLAP,
                        format!(
                            "sibling widgets '{}' and '{}' overlap by {:.1}x{:.1}px",
                            a.id, b.id, inter.w, inter.h
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_a": a.id,
                        "widget_b": b.id,
                        "overlap": [inter.x, inter.y, inter.w, inter.h],
                    })),
                    Some(format!("widget:{}", a.id)),
                ));
            }
        }
    }

    for child in &parent.children {
        check_sibling_overlaps(child, layout, stamp, diagnostics);
    }
}

fn validate_focus_graph(
    all_widgets: &[(&WidgetNode, Option<&str>)],
    focusable_ids: &BTreeSet<String>,
    layout: &LayoutResult,
    stamp: &impl Fn(Diagnostic, Option<String>) -> Diagnostic,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut focus_nodes = Vec::new();
    let mut scopes: BTreeSet<Option<String>> = BTreeSet::new();

    for &(node, _) in all_widgets {
        // Explicit neighbor validation (AE-HUD-0401).
        for (dir, target) in node.nav.explicit_targets() {
            if !focusable_ids.contains(target) {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_BROKEN_NAV_TARGET,
                        format!(
                            "widget '{}' nav.{:?} points to unknown or non-focusable widget '{}'",
                            node.id, dir, target
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_id": node.id,
                        "target": target,
                    })),
                    Some(format!("widget:{}", node.id)),
                ));
            }
        }

        if let Some(cn) = layout.get(&node.id) {
            if node.focusable && node.enabled && cn.visible {
                scopes.insert(node.focus_scope.clone());
                focus_nodes.push(FocusNode {
                    id: node.id.clone(),
                    rect: cn.rect,
                    links: node.nav.clone(),
                    scope: node.focus_scope.clone(),
                    focusable: true,
                });
            }
        }
    }

    if focus_nodes.len() <= 1 {
        return;
    }

    let graph = FocusGraph::build(focus_nodes.clone());
    for scope in scopes {
        let Some(root_id) = graph.first_focusable(scope.as_deref()) else {
            continue;
        };
        let reachable = graph.reachable_from(root_id, scope.as_deref());
        for fn_node in &focus_nodes {
            if fn_node.scope != scope {
                continue;
            }
            if !reachable.contains(&fn_node.id) {
                diagnostics.push(stamp(
                    Diagnostic::new(
                        &codes::HUD_UNREACHABLE_FOCUS,
                        format!(
                            "focusable widget '{}' cannot be reached by gamepad navigation from '{}'",
                            fn_node.id, root_id
                        ),
                    )
                    .with_fix_args(serde_json::json!({
                        "widget_id": fn_node.id,
                        "focus_root": root_id,
                    })),
                    Some(format!("widget:{}", fn_node.id)),
                ));
            }
        }
    }
}
