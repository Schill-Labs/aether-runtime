//! Theme design tokens, reusable style classes, and cascading style resolution.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::nine_slice::NineSliceSpec;
use crate::state_machine::WidgetState;
use crate::types::{Color, Edges, FontSpec, TextAlign, TextShadow};

/// Style override applied by a style class, inline widget style, or active widget state.
///
/// `None` fields inherit from lower-precedence layers (theme base -> class -> inline -> state).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WidgetStyle {
    /// Background fill color (or theme color token name via `background_token`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// Named color token in [`ThemeSheet::colors`] for background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_token: Option<String>,
    /// Foreground / text color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<Color>,
    /// Named color token in [`ThemeSheet::colors`] for foreground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground_token: Option<String>,
    /// Border stroke color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Color>,
    /// Named color token for border.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color_token: Option<String>,
    /// Border thickness in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    /// Corner radius in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    /// Opacity multiplier in `[0, 1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Inner padding around content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<Edges>,
    /// Font specification override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<FontSpec>,
    /// Named font token in [`ThemeSheet::fonts`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_token: Option<String>,
    /// Logical text alignment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_align: Option<TextAlign>,
    /// Optional text drop shadow for legibility over bright 3D scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<TextShadow>,
    /// Optional 9-slice background sprite overriding flat background fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nine_slice: Option<NineSliceSpec>,
    /// Optional accent fill (slider active track, focus ring, toggle active state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<Color>,
    /// Named color token for accent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_token: Option<String>,
    /// Per-state style overrides (e.g. `focused`, `hovered`, `pressed`, `disabled`, `alert`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<WidgetState, Box<WidgetStyle>>,
}

impl WidgetStyle {
    /// Overlay non-`None` fields from `higher` onto `self`, returning the merged style.
    pub fn merged_with(&self, higher: &WidgetStyle) -> WidgetStyle {
        let mut states = self.states.clone();
        for (st, ov) in &higher.states {
            states
                .entry(st.clone())
                .and_modify(|existing| {
                    **existing = existing.merged_with(ov);
                })
                .or_insert_with(|| ov.clone());
        }
        WidgetStyle {
            background: higher.background.or(self.background),
            background_token: higher
                .background_token
                .clone()
                .or_else(|| self.background_token.clone()),
            foreground: higher.foreground.or(self.foreground),
            foreground_token: higher
                .foreground_token
                .clone()
                .or_else(|| self.foreground_token.clone()),
            border_color: higher.border_color.or(self.border_color),
            border_color_token: higher
                .border_color_token
                .clone()
                .or_else(|| self.border_color_token.clone()),
            border_width: higher.border_width.or(self.border_width),
            corner_radius: higher.corner_radius.or(self.corner_radius),
            opacity: higher.opacity.or(self.opacity),
            padding: higher.padding.or(self.padding),
            font: higher.font.clone().or_else(|| self.font.clone()),
            font_token: higher
                .font_token
                .clone()
                .or_else(|| self.font_token.clone()),
            text_align: higher.text_align.or(self.text_align),
            text_shadow: higher.text_shadow.or(self.text_shadow),
            nine_slice: higher
                .nine_slice
                .clone()
                .or_else(|| self.nine_slice.clone()),
            accent: higher.accent.or(self.accent),
            accent_token: higher
                .accent_token
                .clone()
                .or_else(|| self.accent_token.clone()),
            states,
        }
    }
}

/// Fully resolved concrete style values ready for layout and draw emission.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStyle {
    /// Background color (`TRANSPARENT` if unset).
    pub background: Color,
    /// Foreground / text color.
    pub foreground: Color,
    /// Optional border stroke color.
    pub border_color: Option<Color>,
    /// Border stroke width in logical pixels.
    pub border_width: f32,
    /// Corner radius in logical pixels.
    pub corner_radius: f32,
    /// Final opacity multiplier `[0, 1]`.
    pub opacity: f32,
    /// Inner content padding.
    pub padding: Edges,
    /// Resolved font spec.
    pub font: FontSpec,
    /// Logical text alignment.
    pub text_align: TextAlign,
    /// Optional text shadow.
    pub text_shadow: Option<TextShadow>,
    /// Optional 9-slice background.
    pub nine_slice: Option<NineSliceSpec>,
    /// Accent color (focus ring, active slider fill, toggle thumb).
    pub accent: Color,
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            background: Color::TRANSPARENT,
            foreground: Color::WHITE,
            border_color: None,
            border_width: 0.0,
            corner_radius: 0.0,
            opacity: 1.0,
            padding: Edges::ZERO,
            font: FontSpec::default(),
            text_align: TextAlign::Start,
            text_shadow: None,
            nine_slice: None,
            accent: Color::rgba(0.24, 0.72, 1.0, 1.0),
        }
    }
}

/// Versioned theme / stylesheet containing design tokens and named style classes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeSheet {
    /// Human-readable theme name (e.g. `"tactical_dark"`, `"high_contrast"`).
    #[serde(default)]
    pub name: String,
    /// Named color palette tokens (`"bg.panel"`, `"fg.primary"`, `"accent.danger"`).
    #[serde(default)]
    pub colors: BTreeMap<String, Color>,
    /// Named typography scale tokens (`"heading"`, `"body"`, `"mono.hud"`).
    #[serde(default)]
    pub fonts: BTreeMap<String, FontSpec>,
    /// Named spacing tokens in logical pixels (`"sm"`, `"md"`, `"lg"`).
    #[serde(default)]
    pub spacing: BTreeMap<String, f32>,
    /// Named corner radius tokens in logical pixels.
    #[serde(default)]
    pub radii: BTreeMap<String, f32>,
    /// Reusable style classes referenced by widgets via `style_classes`.
    #[serde(default)]
    pub classes: BTreeMap<String, WidgetStyle>,
    /// Default backdrop assumption when validating HUD text drawn directly over 3D scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumed_world_backdrop: Option<Color>,
}

impl ThemeSheet {
    /// Resolve a widget's cascading style from `style_classes`, `inline`, and active `state`.
    pub fn resolve_style(
        &self,
        style_classes: &[String],
        inline: &WidgetStyle,
        state: &WidgetState,
    ) -> ResolvedStyle {
        let mut combined = WidgetStyle::default();
        for class_name in style_classes {
            if let Some(cls) = self.classes.get(class_name) {
                combined = combined.merged_with(cls);
            }
        }
        combined = combined.merged_with(inline);

        // Apply active state override (from merged class + inline state maps).
        if *state != WidgetState::Normal {
            if let Some(state_ov) = combined.states.get(state).cloned() {
                combined = combined.merged_with(&state_ov);
            }
        }

        let resolve_color = |direct: Option<Color>, token: &Option<String>, fallback: Color| {
            direct
                .or_else(|| token.as_ref().and_then(|t| self.colors.get(t).copied()))
                .unwrap_or(fallback)
        };

        let border_color = combined.border_color.or_else(|| {
            combined
                .border_color_token
                .as_ref()
                .and_then(|t| self.colors.get(t).copied())
        });

        let font = combined
            .font
            .clone()
            .or_else(|| {
                combined
                    .font_token
                    .as_ref()
                    .and_then(|t| self.fonts.get(t).cloned())
            })
            .unwrap_or_default();

        let default_fg = self
            .colors
            .get("fg.primary")
            .copied()
            .unwrap_or(Color::WHITE);
        let default_accent = self
            .colors
            .get("accent.primary")
            .copied()
            .unwrap_or_else(|| Color::rgba(0.24, 0.72, 1.0, 1.0));

        ResolvedStyle {
            background: resolve_color(
                combined.background,
                &combined.background_token,
                Color::TRANSPARENT,
            ),
            foreground: resolve_color(combined.foreground, &combined.foreground_token, default_fg),
            border_color,
            border_width: combined.border_width.unwrap_or(0.0).max(0.0),
            corner_radius: combined.corner_radius.unwrap_or(0.0).max(0.0),
            opacity: combined.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            padding: combined.padding.unwrap_or(Edges::ZERO),
            font,
            text_align: combined.text_align.unwrap_or(TextAlign::Start),
            text_shadow: combined.text_shadow,
            nine_slice: combined.nine_slice,
            accent: resolve_color(combined.accent, &combined.accent_token, default_accent),
        }
    }

    /// Collect all referenced color/font token names inside `style` that are missing from this theme.
    pub fn missing_tokens(&self, style: &WidgetStyle) -> Vec<String> {
        let mut missing = Vec::new();
        for tok in [
            &style.background_token,
            &style.foreground_token,
            &style.border_color_token,
            &style.accent_token,
        ]
        .into_iter()
        .flatten()
        {
            if !self.colors.contains_key(tok) {
                missing.push(format!("color:{tok}"));
            }
        }
        if let Some(ft) = &style.font_token {
            if !self.fonts.contains_key(ft) {
                missing.push(format!("font:{ft}"));
            }
        }
        for sub in style.states.values() {
            missing.extend(self.missing_tokens(sub));
        }
        missing
    }
}
