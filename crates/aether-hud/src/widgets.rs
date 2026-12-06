//! Declarative layout descriptors and the complete 16-widget in-game HUD kit.

use serde::{Deserialize, Serialize};

use crate::binding::{DataBinding, ExpectedType};
use crate::interaction::NavLinks;
use crate::state_machine::StateMachineDef;
use crate::theme::WidgetStyle;
use crate::types::{AnchorPreset, AnchorRect, Color, Edges, TextDirection};

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_ghost_delay() -> f32 {
    0.45
}

fn default_ghost_drain() -> f32 {
    0.55
}

fn default_slider_step() -> f32 {
    0.05
}

fn default_minimap_zoom() -> f32 {
    1.0
}

fn default_crosshair_thickness() -> f32 {
    2.0
}

fn default_crosshair_length() -> f32 {
    10.0
}

fn default_crosshair_gap() -> f32 {
    6.0
}

fn default_max_toasts() -> usize {
    4
}

fn default_radial_deadzone() -> f32 {
    0.25
}

/// Primary flow axis for flex-style stack layouts and bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Horizontal row (left-to-right in LTR, right-to-left in RTL).
    #[default]
    Horizontal,
    /// Vertical column (top-to-bottom).
    Vertical,
}

/// Main-axis item distribution in a flex-style stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    /// Pack items at the start of the main axis.
    #[default]
    Start,
    /// Center items along the main axis.
    Center,
    /// Pack items at the end of the main axis.
    End,
    /// Distribute equal space between items (edges flush).
    SpaceBetween,
    /// Equal half-space on outer edges and full space between items.
    SpaceAround,
    /// Equal space between all items and container edges.
    SpaceEvenly,
}

/// Cross-axis alignment in a flex-style stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// Align to cross-axis start.
    #[default]
    Start,
    /// Center along cross-axis.
    Center,
    /// Align to cross-axis end.
    End,
    /// Stretch items to fill cross-axis.
    Stretch,
}

/// Dimension sizing mode for width or height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum SizeSpec {
    /// Intrinsic content size (measured via [`crate::text::TextMeasurer`] or widget geometry).
    #[default]
    Auto,
    /// Fixed logical pixel dimension.
    Fixed(f32),
    /// Percentage (`0..=100`) of parent available space.
    Percent(f32),
    /// Fill remaining parent space (equivalent to `100%` or `flex_grow = 1` in stacks).
    Fill,
}

/// Size and aspect constraints applied after anchor/flex/grid computation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SizeConstraints {
    /// Desired width mode.
    #[serde(default)]
    pub width: SizeSpec,
    /// Desired height mode.
    #[serde(default)]
    pub height: SizeSpec,
    /// Minimum logical width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width: Option<f32>,
    /// Maximum logical width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f32>,
    /// Minimum logical height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f32>,
    /// Maximum logical height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<f32>,
    /// Optional aspect ratio lock (`width / height`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<f32>,
}

/// Flex-style stack container configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StackLayout {
    /// Main axis (`horizontal` or `vertical`).
    #[serde(default)]
    pub direction: Axis,
    /// Main-axis justification.
    #[serde(default)]
    pub justify: Justify,
    /// Cross-axis alignment.
    #[serde(default)]
    pub align: Align,
    /// Logical pixel gap between adjacent children.
    #[serde(default)]
    pub gap: f32,
    /// Wrap children onto new lines when exceeding main-axis bounds.
    #[serde(default)]
    pub wrap: bool,
    /// Cross-axis gap between wrapped lines (defaults to `gap` if `0`).
    #[serde(default)]
    pub wrap_gap: f32,
}

/// Column or row track sizing rule in [`GridLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TrackSize {
    /// Fixed logical pixels.
    Fixed(f32),
    /// Proportional share of remaining track space (`fr`).
    Fraction(f32),
    /// Fit to tallest/widest item in track.
    Auto,
}

impl Default for TrackSize {
    fn default() -> Self {
        Self::Fraction(1.0)
    }
}

/// 2D grid container configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridLayout {
    /// Explicit column track specs (if empty, uses `columns` equal `1fr` tracks).
    #[serde(default)]
    pub column_tracks: Vec<TrackSize>,
    /// Shorthand equal-fraction column count when `column_tracks` is empty (default `2`).
    #[serde(default = "default_grid_cols")]
    pub columns: usize,
    /// Row track height (`Auto` uses tallest child in row).
    #[serde(default)]
    pub row_size: TrackSize,
    /// Horizontal gap between columns in logical pixels.
    #[serde(default)]
    pub col_gap: f32,
    /// Vertical gap between rows in logical pixels.
    #[serde(default)]
    pub row_gap: f32,
}

fn default_grid_cols() -> usize {
    2
}

impl Default for GridLayout {
    fn default() -> Self {
        Self {
            column_tracks: Vec::new(),
            columns: 2,
            row_size: TrackSize::Auto,
            col_gap: 8.0,
            row_gap: 8.0,
        }
    }
}

/// How a container arranges its direct children.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum LayoutMode {
    /// Anchor + pivot + offset positioning inside the container content rect.
    #[default]
    Absolute,
    /// Flex-style row/column stack with grow/shrink/wrap.
    Stack(StackLayout),
    /// Structured 2D column/row grid.
    Grid(GridLayout),
}

/// Layout placement and flex/grid participation properties on every [`WidgetNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WidgetLayout {
    /// Optional shorthand anchor preset (resolved if `anchors` is `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_preset: Option<AnchorPreset>,
    /// Explicit normalized anchor rectangle `[min, max]` in parent bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchors: Option<AnchorRect>,
    /// Normalized pivot point inside widget bounds (`[0,0]` top-left .. `[1,1]` bottom-right).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<[f32; 2]>,
    /// Logical offset `[x, y]` from anchor point (or stretch margin offsets).
    #[serde(default)]
    pub offset: [f32; 2],
    /// Size and aspect constraints.
    #[serde(default)]
    pub constraints: SizeConstraints,
    /// Outer margins (`left`/`right` act as logical `start`/`end` and mirror under RTL).
    #[serde(default)]
    pub margin: Edges,
    /// How this node lays out its children.
    #[serde(default)]
    pub children_layout: LayoutMode,
    /// Flex grow factor when parent uses [`LayoutMode::Stack`].
    #[serde(default)]
    pub flex_grow: f32,
    /// Flex shrink factor when parent uses [`LayoutMode::Stack`] (default `1.0`).
    #[serde(default = "default_one")]
    pub flex_shrink: f32,
    /// Cross-axis alignment override inside a stack parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align_self: Option<Align>,
    /// Column span inside a [`LayoutMode::Grid`] parent (default `1`).
    #[serde(default = "default_span")]
    pub col_span: usize,
    /// Row span inside a [`LayoutMode::Grid`] parent (default `1`).
    #[serde(default = "default_span")]
    pub row_span: usize,
    /// When true on a top-level widget, anchor against `safe_rect` rather than full `canvas_rect`,
    /// and enforce `AE-HUD-0201` safe-area validation.
    #[serde(default = "default_true")]
    pub respect_safe_area: bool,
    /// Whether horizontal anchors, offsets, and stack/grid flow mirror in RTL locales (default `true`).
    /// Set `false` for world-oriented elements like crosshairs or compass roses.
    #[serde(default = "default_true")]
    pub mirror_in_rtl: bool,
    /// Optional explicit direction override (`Auto` inherits parent/viewport direction).
    #[serde(default)]
    pub direction: TextDirection,
    /// Invisible extra hit-target padding around the visual box (WCAG 2.5.5 touch ergonomics).
    #[serde(default)]
    pub hit_padding: Edges,
    /// Clip descendant draw commands to this widget's rect (`PushClip`/`PopClip`).
    #[serde(default)]
    pub clip_children: bool,
    /// Relative z-order among siblings (higher draws later / on top).
    #[serde(default)]
    pub z_index: i32,
}

fn default_span() -> usize {
    1
}

impl Default for WidgetLayout {
    fn default() -> Self {
        Self {
            anchor_preset: None,
            anchors: None,
            pivot: None,
            offset: [0.0, 0.0],
            constraints: SizeConstraints::default(),
            margin: Edges::ZERO,
            children_layout: LayoutMode::Absolute,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            align_self: None,
            col_span: 1,
            row_span: 1,
            respect_safe_area: true,
            mirror_in_rtl: true,
            direction: TextDirection::Auto,
            hit_padding: Edges::ZERO,
            clip_children: false,
            z_index: 0,
        }
    }
}

impl WidgetLayout {
    /// Resolve effective `(AnchorRect, pivot)` from explicit fields or `anchor_preset`.
    pub fn resolved_anchor_and_pivot(&self) -> (AnchorRect, [f32; 2]) {
        let (preset_anchor, preset_pivot) = self
            .anchor_preset
            .map(AnchorPreset::to_anchor_and_pivot)
            .unwrap_or((AnchorRect::TOP_LEFT, [0.0, 0.0]));
        (
            self.anchors.unwrap_or(preset_anchor),
            self.pivot.unwrap_or(preset_pivot),
        )
    }
}

/// Image fitting mode inside [`WidgetKind::Image`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageScaleMode {
    /// Stretch to fill widget rect.
    #[default]
    Stretch,
    /// Preserve source aspect ratio inside rect (letterboxed).
    Contain,
    /// Fill rect preserving aspect ratio (cropped UV).
    Cover,
    /// Render via [`crate::nine_slice::NineSliceSpec`] (uses style or widget `nine_slice`).
    NineSlice,
}

/// Fill direction for [`WidgetKind::ProgressBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarFillDirection {
    /// Leading to trailing (left-to-right in LTR, right-to-left in RTL).
    #[default]
    StartToEnd,
    /// Trailing to leading.
    EndToStart,
    /// Bottom to top (vertical meter).
    BottomToTop,
    /// Top to bottom.
    TopToBottom,
}

/// Minimap viewport silhouette passed to the renderer hook.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MinimapShape {
    /// Circular radar mask.
    #[default]
    Circle,
    /// Rectangular / rounded-rect map frame.
    Rect,
}

/// One minimap marker/blip rendered over the minimap hook.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MinimapBlip {
    /// Unique blip id.
    pub id: String,
    /// World/map position `[x, y]`.
    pub pos: [f32; 2],
    /// Semantic kind (e.g. `"enemy"`, `"objective"`, `"ally"`, `"checkpoint"`).
    pub kind: String,
    /// Display tint color.
    pub color: Color,
    /// Optional icon texture key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Reticle geometry style for [`WidgetKind::Crosshair`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrosshairStyle {
    /// Four cardinal ticks + optional center dot.
    #[default]
    Cross,
    /// Center dot only.
    Dot,
    /// Circular ring + optional center dot.
    Circle,
    /// Tactical downward chevron.
    Chevron,
    /// Left/right curved/vertical brackets.
    Bracket,
}

/// Floating combat number severity/styling category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageNumberKind {
    /// Standard hit damage.
    #[default]
    Normal,
    /// Critical strike (larger punch-in scale + accent color).
    Crit,
    /// Healing/restoration (`+N`).
    Heal,
    /// Shield/armor absorption.
    Shield,
    /// Blocked/glancing/immune hit.
    Blocked,
}

/// One live floating damage number managed by [`crate::runtime::HudRuntime`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DamageNumber {
    /// Deterministic monotonic id.
    pub id: u64,
    /// Origin screen position `[x, y]` in logical HUD coordinates.
    pub screen_pos: [f32; 2],
    /// Numeric value displayed (or custom text when `label` is `Some`).
    pub value: f32,
    /// Optional custom callout (e.g. `"IMMUNE"`, `"PARRY"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Combat styling kind.
    #[serde(default)]
    pub kind: DamageNumberKind,
    /// Elapsed age in seconds.
    #[serde(default)]
    pub age_s: f32,
    /// Total lifetime in seconds.
    pub lifetime_s: f32,
    /// Upward rise distance in logical pixels over lifetime.
    pub rise_px: f32,
    /// Horizontal drift distance in logical pixels over lifetime.
    pub drift_x: f32,
}

/// Runtime data for one populated slot inside [`WidgetKind::InventoryGrid`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InventorySlotData {
    /// Zero-based column index.
    pub col: u32,
    /// Zero-based row index.
    pub row: u32,
    /// Stable item identifier.
    pub item_id: String,
    /// Optional localised item name key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_key: Option<String>,
    /// Icon texture key.
    pub icon: String,
    /// Stack quantity (`> 1` draws a stack badge).
    #[serde(default = "default_qty")]
    pub quantity: u32,
    /// Rarity border color.
    #[serde(default)]
    pub rarity_color: Color,
}

fn default_qty() -> u32 {
    1
}

/// Toast urgency level for [`WidgetKind::NotificationToast`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastSeverity {
    /// Informational toast (item picked up, checkpoint saved).
    #[default]
    Info,
    /// Positive milestone (quest complete, level up).
    Success,
    /// Cautionary alert (low durability, storm incoming).
    Warning,
    /// Critical error or failure.
    Error,
}

/// One live notification toast item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToastEntry {
    /// Deterministic monotonic id.
    pub id: u64,
    /// Title text or loc key.
    pub title: String,
    /// Body text or loc key.
    pub body: String,
    /// Optional icon texture key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Visual severity.
    #[serde(default)]
    pub severity: ToastSeverity,
    /// Elapsed age in seconds.
    #[serde(default)]
    pub age_s: f32,
    /// Total display duration in seconds.
    pub duration_s: f32,
}

/// Branching dialogue choice item inside [`WidgetKind::DialogSubtitle`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogChoice {
    /// Choice action identifier.
    pub id: String,
    /// Localisation key or literal choice text.
    pub text_key: String,
    /// Whether the choice is currently selectable.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// One wedge inside [`WidgetKind::RadialMenu`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadialSlice {
    /// Action id emitted when selected.
    pub action_id: String,
    /// Localisation key or label for this wedge.
    pub label_key: String,
    /// Optional icon texture key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Optional accent tint override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Whether this wedge can be picked.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// The 16 AAA in-game HUD widget types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "widget", rename_all = "snake_case")]
pub enum WidgetKind {
    /// 1. Structural container panel (solid fill, border, corner radius, or 9-slice frame).
    Panel,

    /// 2. Text label supporting localisation keys, `{path}` templates, and direct bindings.
    Label {
        /// Literal fallback text (used when `loc_key` is absent).
        #[serde(default)]
        text: String,
        /// Localisation key in [`crate::text::LocTable`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loc_key: Option<String>,
        /// Optional direct value binding (formatted via `binding.format` or template).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<DataBinding>,
        /// Wrap text to container width.
        #[serde(default)]
        wrap: bool,
    },

    /// 3. Textured image / icon / 9-slice sprite.
    Image {
        /// Texture asset path or atlas id.
        texture: String,
        /// Source texture size `[w, h]` (needed for `Contain`/`Cover`/`NineSlice`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        texture_size: Option<[f32; 2]>,
        /// Optional explicit UV rect `[u0, v0, u1, v1]`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uv: Option<[f32; 4]>,
        /// Tint multiplier.
        #[serde(default)]
        tint: Color,
        /// Scaling rule.
        #[serde(default)]
        scale_mode: ImageScaleMode,
    },

    /// 4. Interactive focusable button emitting [`crate::interaction::HudEvent::ButtonActivated`].
    Button {
        /// Button label literal fallback.
        #[serde(default)]
        text: String,
        /// Localisation key for the button label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loc_key: Option<String>,
        /// Optional icon texture key.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
        /// Action identifier emitted on confirm/click.
        action_id: String,
    },

    /// 5. Interactive boolean toggle bound two-way to a [`crate::binding::DataStore`] bool path.
    Toggle {
        /// Label literal fallback.
        #[serde(default)]
        text: String,
        /// Localisation key for the toggle label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loc_key: Option<String>,
        /// Bound boolean path (e.g. `"settings.subtitles"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        /// Initial/fallback checked state when unbound.
        #[serde(default)]
        default_checked: bool,
    },

    /// 6. Interactive scalar slider bound two-way to a [`crate::binding::DataStore`] numeric path.
    Slider {
        /// Label literal fallback.
        #[serde(default)]
        text: String,
        /// Localisation key for the slider label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        loc_key: Option<String>,
        /// Bound float path (e.g. `"settings.master_volume"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        /// Minimum value.
        min: f32,
        /// Maximum value.
        max: f32,
        /// Step increment for gamepad Left/Right nudging.
        #[serde(default = "default_slider_step")]
        step: f32,
        /// Initial/fallback value when unbound.
        #[serde(default)]
        default_value: f32,
    },

    /// 7. Progress / health / shield / RPM bar with segments and delayed-damage ghost trail.
    ProgressBar {
        /// Value binding (typically `DataBinding::ratio("player.health", "player.max_health")`).
        binding: DataBinding,
        /// Number of discrete visual segments (`0` or `1` = continuous bar; `> 1` draws dividers).
        #[serde(default)]
        segments: u32,
        /// Fill color for the live bar.
        fill_color: Color,
        /// Enable AAA delayed-damage ghost bar trailing behind rapid drops.
        #[serde(default)]
        delayed_ghost: bool,
        /// Hold time in seconds before the ghost trail starts draining.
        #[serde(default = "default_ghost_delay")]
        ghost_delay_s: f32,
        /// Drain rate in normalized bar fraction per second.
        #[serde(default = "default_ghost_drain")]
        ghost_drain_per_sec: f32,
        /// Ghost trail color (typically white/amber/pale-red).
        #[serde(default = "default_ghost_color")]
        ghost_color: Color,
        /// Bar fill direction.
        #[serde(default)]
        fill_direction: BarFillDirection,
        /// Optional overlay label template (e.g. `"{player.health:.0} / {player.max_health:.0}"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label_template: Option<String>,
    },

    /// 8. Render-agnostic minimap compositing hook emitting [`crate::draw_list::DrawCommand::MinimapViewport`].
    MinimapHook {
        /// Circular radar or rectangular minimap silhouette.
        #[serde(default)]
        shape: MinimapShape,
        /// Rotate map with player heading (`true`) or lock North-up (`false`).
        #[serde(default)]
        rotate_with_player: bool,
        /// Optional zoom binding path (defaults to `default_zoom`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zoom_binding: Option<String>,
        /// Fallback zoom scale.
        #[serde(default = "default_minimap_zoom")]
        default_zoom: f32,
        /// Optional `Vec2` binding for player world coordinates.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player_pos_binding: Option<String>,
        /// Optional float binding (radians) for player heading.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player_heading_binding: Option<String>,
    },

    /// 9. Dynamic combat crosshair with recoil spread expansion and hitmarker ticks.
    Crosshair {
        /// Reticle geometry style.
        #[serde(default)]
        style: CrosshairStyle,
        /// Base inner gap in logical pixels.
        #[serde(default = "default_crosshair_gap")]
        base_gap: f32,
        /// Maximum additional spread gap in logical pixels when spread == 1.0.
        #[serde(default = "default_crosshair_spread_max")]
        max_spread_px: f32,
        /// Reticle arm length in logical pixels.
        #[serde(default = "default_crosshair_length")]
        arm_length: f32,
        /// Reticle stroke thickness in logical pixels.
        #[serde(default = "default_crosshair_thickness")]
        thickness: f32,
        /// Draw a center dot.
        #[serde(default = "default_true")]
        center_dot: bool,
        /// Optional normalized `[0, 1]` spread/recoil binding path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spread_binding: Option<String>,
        /// Optional hit-marker intensity `[0, 1]` binding path (draws diagonal X ticks when > 0).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hit_marker_binding: Option<String>,
        /// Optional hitmarker tint color.
        #[serde(default = "default_hit_color")]
        hit_marker_color: Color,
    },

    /// 10. Floating combat damage numbers layer driven by [`crate::runtime::HudRuntime::spawn_damage_number`].
    DamageNumbers {
        /// Base font size for normal numbers (crits scale up by `crit_scale`).
        #[serde(default = "default_dmg_font")]
        base_font_size: f32,
        /// Scale multiplier for critical strikes.
        #[serde(default = "default_crit_scale")]
        crit_scale: f32,
        /// Color for normal damage.
        #[serde(default = "default_dmg_normal")]
        normal_color: Color,
        /// Color for critical hits.
        #[serde(default = "default_dmg_crit")]
        crit_color: Color,
        /// Color for heals.
        #[serde(default = "default_dmg_heal")]
        heal_color: Color,
        /// Color for shield damage.
        #[serde(default = "default_dmg_shield")]
        shield_color: Color,
        /// Maximum simultaneous floating numbers rendered (oldest evicted deterministically).
        #[serde(default = "default_max_dmg")]
        max_active: usize,
    },

    /// 11. Ability / gadget slot with icon, input prompt badge, radial cooldown sweep, and charges.
    AbilityIcon {
        /// Ability icon texture path.
        icon: String,
        /// Action key looked up in [`crate::interaction::InputBindingMap::prompts`].
        #[serde(default)]
        prompt_action: String,
        /// Cooldown remaining ratio binding (`cooldown_remaining / cooldown_total`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cooldown_binding: Option<DataBinding>,
        /// Optional integer charges/ammo count binding path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        charges_binding: Option<String>,
        /// Optional boolean ready/usable binding path (dims icon when false).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usable_binding: Option<String>,
        /// Cooldown radial overlay color.
        #[serde(default = "default_cooldown_color")]
        sweep_color: Color,
    },

    /// 12. Interactive 2D inventory / hotbar slot grid with rarity frames and stack counts.
    InventoryGrid {
        /// Number of columns.
        cols: u32,
        /// Number of rows.
        rows: u32,
        /// Logical pixel size of each square slot.
        slot_size: f32,
        /// Logical pixel gap between slots.
        #[serde(default = "default_slot_gap")]
        slot_gap: f32,
        /// Optional selected slot index binding path (`0..cols*rows`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected_binding: Option<String>,
    },

    /// 13. Floating contextual tooltip automatically clamped to viewport safe area.
    Tooltip {
        /// Title loc key or literal.
        #[serde(default)]
        title_key: String,
        /// Body loc key or literal.
        #[serde(default)]
        body_key: String,
        /// Optional dynamic title binding path overriding `title_key`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title_binding: Option<String>,
        /// Optional dynamic body binding path overriding `body_key`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body_binding: Option<String>,
        /// Optional visibility boolean binding path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible_binding: Option<String>,
        /// Optional widget id to anchor the tooltip adjacent to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor_widget_id: Option<String>,
    },

    /// 14. Narrative dialog / closed-caption subtitle bar with speaker plate and optional choices.
    DialogSubtitle {
        /// Speaker name loc key or literal.
        #[serde(default)]
        speaker_key: String,
        /// Body text loc key or literal.
        #[serde(default)]
        body_key: String,
        /// Optional binding overriding speaker name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speaker_binding: Option<String>,
        /// Optional binding overriding body text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body_binding: Option<String>,
        /// Optional portrait image texture key.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        portrait: Option<String>,
        /// Characters revealed per second (`0.0` = instant full reveal).
        #[serde(default)]
        typewriter_cps: f32,
        /// Static or initial dialogue choices.
        #[serde(default)]
        choices: Vec<DialogChoice>,
    },

    /// 15. Notification toast stack (slides/fades queued toasts with severity styling).
    NotificationToast {
        /// Maximum simultaneous visible toasts.
        #[serde(default = "default_max_toasts")]
        max_visible: usize,
        /// Vertical gap between stacked toasts.
        #[serde(default = "default_slot_gap")]
        gap: f32,
        /// Stack downward (`false`) or upward (`true`).
        #[serde(default)]
        grow_upward: bool,
        /// Individual toast height in logical pixels.
        #[serde(default = "default_toast_h")]
        toast_height: f32,
    },

    /// 16. Controller-friendly radial weapon/item/emote wheel with deadzone and angular snap.
    RadialMenu {
        /// Inner cutout radius in logical pixels.
        inner_radius: f32,
        /// Outer wheel radius in logical pixels.
        outer_radius: f32,
        /// Stick magnitude deadzone in `[0, 1]`.
        #[serde(default = "default_radial_deadzone")]
        deadzone: f32,
        /// Optional boolean visibility binding path (e.g. `"hud.radial_open"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open_binding: Option<String>,
        /// Ordered wedges clockwise starting from top (`-PI/2`).
        slices: Vec<RadialSlice>,
    },
}

fn default_ghost_color() -> Color {
    Color::rgba(1.0, 0.92, 0.72, 0.92)
}

fn default_crosshair_spread_max() -> f32 {
    24.0
}

fn default_hit_color() -> Color {
    Color::rgba(1.0, 0.25, 0.25, 1.0)
}

fn default_dmg_font() -> f32 {
    20.0
}

fn default_crit_scale() -> f32 {
    1.45
}

fn default_dmg_normal() -> Color {
    Color::rgba(1.0, 1.0, 1.0, 1.0)
}

fn default_dmg_crit() -> Color {
    Color::rgba(1.0, 0.82, 0.18, 1.0)
}

fn default_dmg_heal() -> Color {
    Color::rgba(0.28, 0.92, 0.48, 1.0)
}

fn default_dmg_shield() -> Color {
    Color::rgba(0.32, 0.78, 1.0, 1.0)
}

fn default_max_dmg() -> usize {
    32
}

fn default_cooldown_color() -> Color {
    Color::rgba(0.05, 0.08, 0.14, 0.78)
}

fn default_slot_gap() -> f32 {
    8.0
}

fn default_toast_h() -> f32 {
    58.0
}

/// One node in the declarative HUD widget tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WidgetNode {
    /// Unique stable widget identifier across the entire HUD document.
    pub id: String,
    /// Concrete widget variant and widget-specific configuration.
    pub kind: WidgetKind,
    /// Layout positioning, container flow, anchors, constraints, RTL, and hit-padding.
    #[serde(default)]
    pub layout: WidgetLayout,
    /// Named style classes in [`crate::theme::ThemeSheet::classes`] applied in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub style_classes: Vec<String>,
    /// Inline style overrides taking precedence over `style_classes`.
    #[serde(default)]
    pub style: WidgetStyle,
    /// Static visibility flag.
    #[serde(default = "default_true")]
    pub visible: bool,
    /// Optional boolean data binding controlling runtime visibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_binding: Option<String>,
    /// Static interactivity enabled flag.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Whether this widget can receive gamepad/keyboard focus.
    #[serde(default)]
    pub focusable: bool,
    /// Explicit directional focus neighbor links.
    #[serde(default)]
    pub nav: NavLinks,
    /// Optional modal/panel focus scope name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_scope: Option<String>,
    /// Optional declarative state machine driven by interaction or data thresholds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_machine: Option<StateMachineDef>,
    /// Ordered child widgets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<WidgetNode>,
}

impl WidgetNode {
    /// Construct a new widget node with default layout and styling.
    pub fn new(id: impl Into<String>, kind: WidgetKind) -> Self {
        let focusable = matches!(
            kind,
            WidgetKind::Button { .. }
                | WidgetKind::Toggle { .. }
                | WidgetKind::Slider { .. }
                | WidgetKind::InventoryGrid { .. }
        );
        Self {
            id: id.into(),
            kind,
            layout: WidgetLayout::default(),
            style_classes: Vec::new(),
            style: WidgetStyle::default(),
            visible: true,
            visible_binding: None,
            enabled: true,
            focusable,
            nav: NavLinks::default(),
            focus_scope: None,
            state_machine: None,
            children: Vec::new(),
        }
    }

    /// True if this widget is interactive (subject to touch target size checks).
    pub fn is_interactive(&self) -> bool {
        self.focusable
            || matches!(
                self.kind,
                WidgetKind::Button { .. }
                    | WidgetKind::Toggle { .. }
                    | WidgetKind::Slider { .. }
                    | WidgetKind::InventoryGrid { .. }
            )
    }

    /// Collect all `(binding_path, expected_type)` references declared by this widget (not children).
    pub fn declared_bindings(&self) -> Vec<(String, ExpectedType)> {
        let mut out = Vec::new();
        if let Some(p) = &self.visible_binding {
            out.push((p.clone(), ExpectedType::Bool));
        }
        match &self.kind {
            WidgetKind::Label { binding, .. } => {
                if let Some(b) = binding {
                    out.push((b.path.clone(), ExpectedType::Text));
                    if let Some(m) = &b.max_path {
                        out.push((m.clone(), ExpectedType::Number));
                    }
                }
            }
            WidgetKind::Toggle { binding, .. } => {
                if let Some(p) = binding {
                    out.push((p.clone(), ExpectedType::Bool));
                }
            }
            WidgetKind::Slider { binding, .. } => {
                if let Some(p) = binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
            }
            WidgetKind::ProgressBar { binding, .. } => {
                out.push((binding.path.clone(), ExpectedType::Number));
                if let Some(m) = &binding.max_path {
                    out.push((m.clone(), ExpectedType::Number));
                }
            }
            WidgetKind::MinimapHook {
                zoom_binding,
                player_pos_binding,
                player_heading_binding,
                ..
            } => {
                if let Some(p) = zoom_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
                if let Some(p) = player_pos_binding {
                    out.push((p.clone(), ExpectedType::Vec2));
                }
                if let Some(p) = player_heading_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
            }
            WidgetKind::Crosshair {
                spread_binding,
                hit_marker_binding,
                ..
            } => {
                if let Some(p) = spread_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
                if let Some(p) = hit_marker_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
            }
            WidgetKind::AbilityIcon {
                cooldown_binding,
                charges_binding,
                usable_binding,
                ..
            } => {
                if let Some(b) = cooldown_binding {
                    out.push((b.path.clone(), ExpectedType::Number));
                    if let Some(m) = &b.max_path {
                        out.push((m.clone(), ExpectedType::Number));
                    }
                }
                if let Some(p) = charges_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
                if let Some(p) = usable_binding {
                    out.push((p.clone(), ExpectedType::Bool));
                }
            }
            WidgetKind::InventoryGrid {
                selected_binding, ..
            } => {
                if let Some(p) = selected_binding {
                    out.push((p.clone(), ExpectedType::Number));
                }
            }
            WidgetKind::Tooltip {
                title_binding,
                body_binding,
                visible_binding,
                ..
            } => {
                if let Some(p) = title_binding {
                    out.push((p.clone(), ExpectedType::Text));
                }
                if let Some(p) = body_binding {
                    out.push((p.clone(), ExpectedType::Text));
                }
                if let Some(p) = visible_binding {
                    out.push((p.clone(), ExpectedType::Bool));
                }
            }
            WidgetKind::DialogSubtitle {
                speaker_binding,
                body_binding,
                ..
            } => {
                if let Some(p) = speaker_binding {
                    out.push((p.clone(), ExpectedType::Text));
                }
                if let Some(p) = body_binding {
                    out.push((p.clone(), ExpectedType::Text));
                }
            }
            WidgetKind::RadialMenu { open_binding, .. } => {
                if let Some(p) = open_binding {
                    out.push((p.clone(), ExpectedType::Bool));
                }
            }
            WidgetKind::Panel
            | WidgetKind::Image { .. }
            | WidgetKind::Button { .. }
            | WidgetKind::DamageNumbers { .. }
            | WidgetKind::NotificationToast { .. } => {}
        }

        // Also include paths referenced by state machine triggers.
        if let Some(sm) = &self.state_machine {
            for tr in &sm.transitions {
                match &tr.condition {
                    crate::state_machine::StateTrigger::DataThreshold { path, .. } => {
                        out.push((path.clone(), ExpectedType::Number));
                    }
                    crate::state_machine::StateTrigger::DataRatioThreshold {
                        path,
                        max_path,
                        ..
                    } => {
                        out.push((path.clone(), ExpectedType::Number));
                        out.push((max_path.clone(), ExpectedType::Number));
                    }
                    crate::state_machine::StateTrigger::DataBool { path, .. } => {
                        out.push((path.clone(), ExpectedType::Bool));
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Collect localisation keys referenced directly by this widget (not children).
    pub fn declared_loc_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        match &self.kind {
            WidgetKind::Label {
                loc_key: Some(k), ..
            }
            | WidgetKind::Button {
                loc_key: Some(k), ..
            }
            | WidgetKind::Toggle {
                loc_key: Some(k), ..
            }
            | WidgetKind::Slider {
                loc_key: Some(k), ..
            } => keys.push(k.clone()),
            WidgetKind::Tooltip {
                title_key,
                body_key,
                ..
            } => {
                if !title_key.is_empty() {
                    keys.push(title_key.clone());
                }
                if !body_key.is_empty() {
                    keys.push(body_key.clone());
                }
            }
            WidgetKind::DialogSubtitle {
                speaker_key,
                body_key,
                choices,
                ..
            } => {
                if !speaker_key.is_empty() {
                    keys.push(speaker_key.clone());
                }
                if !body_key.is_empty() {
                    keys.push(body_key.clone());
                }
                for c in choices {
                    if !c.text_key.is_empty() {
                        keys.push(c.text_key.clone());
                    }
                }
            }
            WidgetKind::RadialMenu { slices, .. } => {
                for s in slices {
                    if !s.label_key.is_empty() {
                        keys.push(s.label_key.clone());
                    }
                }
            }
            _ => {}
        }
        keys
    }

    /// Depth-first pre-order traversal over the widget tree.
    pub fn visit<'a>(&'a self, f: &mut impl FnMut(&'a WidgetNode, Option<&'a str>)) {
        fn rec<'a>(
            node: &'a WidgetNode,
            parent: Option<&'a str>,
            f: &mut impl FnMut(&'a WidgetNode, Option<&'a str>),
        ) {
            f(node, parent);
            for child in &node.children {
                rec(child, Some(node.id.as_str()), f);
            }
        }
        rec(self, None, f);
    }

    /// Find a widget by id in this subtree.
    pub fn find(&self, id: &str) -> Option<&WidgetNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find(id) {
                return Some(found);
            }
        }
        None
    }

    /// Find a mutable widget by id in this subtree.
    pub fn find_mut(&mut self, id: &str) -> Option<&mut WidgetNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &mut self.children {
            if let Some(found) = child.find_mut(id) {
                return Some(found);
            }
        }
        None
    }
}
