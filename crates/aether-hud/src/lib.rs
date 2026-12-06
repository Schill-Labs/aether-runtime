#![warn(missing_docs)]
//! Data-driven, render-agnostic in-game UI/HUD layout and widget kit (`aether.hud.v1`).
//!
//! `aether-hud` owns the **in-game HUD and menu layer** (separate from `aether-editor` /
//! `aether-studio` authoring chrome and render-agnostic with respect to `aether-render`):
//!
//! - **Responsive layout** ([`layout`], [`types`]): normalized anchors, pivots, safe-area presets
//!   & hardware insets, flex-style stacks (wrap/grow/shrink/justify/align), CSS-style 2D grids,
//!   min/max/aspect constraints, DPI/scale modes (`ConstantPixelSize`, `ConstantPhysicalSize`,
//!   `ScaleWithScreenSize`, `DpiCurve`), ultrawide aspect clamping, text measurement via
//!   [`text::TextMeasurer`], multi-locale [`text::LocTable`], RTL mirroring, and 9-slice expansion.
//! - **16 AAA HUD widgets** ([`widgets`]): `Panel`, `Label`, `Image`, `Button`, `Toggle`,
//!   `Slider`, `ProgressBar` (segmented + delayed-damage ghost), `MinimapHook`, `Crosshair`,
//!   `DamageNumbers`, `AbilityIcon` (radial cooldown sweep + prompt badge + charges),
//!   `InventoryGrid`, `Tooltip`, `DialogSubtitle`, `NotificationToast`, and `RadialMenu`.
//! - **Interaction & motion** ([`interaction`], [`tween`], [`state_machine`], [`binding`]):
//!   hybrid explicit+spatial gamepad directional [`interaction::FocusGraph`], abstract
//!   [`interaction::InputBindingMap`], fixed-dt [`tween::TweenEngine`] with 21 easing curves,
//!   data/interaction-driven [`state_machine::StateMachineDef`], and flat key-path
//!   [`binding::DataStore`].
//! - **Validation** ([`validate`]): coded `aether-diag` (`AE-HUD-*`) diagnostics covering missing
//!   bindings, safe-area violations, sibling overlap, WCAG 2.1 AA/AAA contrast, minimum touch
//!   targets, broken/unreachable focus links, and invalid 9-slice sprites.
//! - **Deterministic output** ([`draw_list`]): render-agnostic [`draw_list::DrawList`] with
//!   balanced clips and FNV-1a canonical snapshot digests.

pub mod binding;
pub mod document;
pub mod draw_list;
pub mod interaction;
pub mod layout;
pub mod nine_slice;
pub mod runtime;
pub mod state_machine;
pub mod text;
pub mod theme;
pub mod tween;
pub mod types;
pub mod validate;
pub mod widgets;

pub use binding::{CompareOp, DataBinding, DataStore, DataValue, ExpectedType};
pub use document::{HudDocument, HUD_SCHEMA, HUD_SCHEMA_VERSION};
pub use draw_list::{DrawCommand, DrawList};
pub use interaction::{
    FocusDirection, FocusGraph, FocusNode, HudEvent, InputBindingMap, InputDeviceKind, NavLinks,
    UiAction, UiInputEvent,
};
pub use layout::{compute_layout, ComputedNode, LayoutContext, LayoutResult};
pub use nine_slice::{compute_nine_slice_patches, NineSlicePatch, NineSliceSpec};
pub use runtime::{HudRuntime, ProgressGhostState};
pub use state_machine::{
    StateMachineDef, StateTransition, StateTransitionTween, StateTrigger, WidgetState,
    WidgetStateMap,
};
pub use text::{
    detect_text_direction, format_template, is_rtl_char, LocTable, MonospaceTextMeasurer,
    ProportionalApproxMeasurer, TextLineMetric, TextMeasurer, TextMetrics,
};
pub use theme::{ResolvedStyle, ThemeSheet, WidgetStyle};
pub use tween::{ColorTween, Easing, LoopMode, TweenEngine, TweenProperty, TweenTrack};
pub use types::{
    AnchorPreset, AnchorRect, AspectMode, Color, Edges, FontSpec, FontWeight, MatchMode, Rect,
    ResolvedViewport, SafeAreaConfig, SafeAreaPreset, ScaleMode, TextAlign, TextDirection,
    TextShadow, Viewport,
};
pub use validate::{validate_hud, ValidationOptions, WcagLevel};
pub use widgets::{
    Align, Axis, BarFillDirection, CrosshairStyle, DamageNumber, DamageNumberKind, DialogChoice,
    GridLayout, ImageScaleMode, InventorySlotData, Justify, LayoutMode, MinimapBlip, MinimapShape,
    RadialSlice, SizeConstraints, SizeSpec, StackLayout, ToastEntry, ToastSeverity, TrackSize,
    WidgetKind, WidgetLayout, WidgetNode,
};
