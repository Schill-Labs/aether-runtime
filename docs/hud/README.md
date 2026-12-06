# Aether In-Game UI/HUD Kit (`aether-hud`)

`crates/aether-hud` is Aether's pure-Rust, render-agnostic, data-driven **in-game UI and HUD** subsystem (`aether.hud.v1`).

## Separation of Concerns

`aether-hud` intentionally owns **runtime player HUDs and in-game menus** and does **not** duplicate editor authoring chrome or GPU rendering:

| Layer | Crate | Responsibility |
| --- | --- | --- |
| Editor core | `aether-editor` | Scene command registry, transactions, undo history, picking. |
| Studio desktop UI | `aether-studio` | Immediate-mode desktop panels (`chrome.rs`, `ui.rs`, `ui_renderer.rs`). |
| **In-game HUD & menus** | **`aether-hud`** | **Versioned JSON layouts, themes, responsive layout, 16 gameplay widgets, gamepad focus navigation, data binding, tweens, WCAG/safe-area validation, deterministic `DrawList`.** |
| Renderer | `aether-render` | GPU submission (consumes `DrawList` in its overlay pass, e.g. `frame_with_overlay`). |

`aether-hud` depends only on `aether-diag`, `serde`, and `serde_json` — zero GPU APIs, zero OS font handles, zero wall-clock calls, and 100% deterministic headless execution.

---

## AAA Practices Adopted

The architecture synthesizes proven patterns from shipping AAA game engines and accessibility standards:

1. **Unreal Engine (UMG + CommonUI + MVVM)**:
   - Normalized anchor boxes (`AnchorRect { min, max }`), `ScaleMode::DpiCurve` (piecewise-linear resolution curve) and `MatchMode::ShortestSide`, and safe-area container margins (`USafeZone` equivalent via `SafeAreaConfig` + `respect_safe_area`).
   - Abstract action routing (`UiAction`, `InputBindingMap`, per-device prompt labels across KBM/Xbox/PlayStation/Switch) and modal focus scoping (`active_focus_scope`).
   - Decoupled MVVM-style flat path binding (`DataStore` paths like `player.health` -> `ProgressBar` / `Label` / `StateMachineDef`) with dirty-key tracking and zero direct entity coupling.
2. **Unity (UI Toolkit & uGUI CanvasScaler)**:
   - Retained document tree (`HudDocument`) separated from cascading design tokens & stylesheets (`ThemeSheet` with color/font/spacing/radius tokens and reusable style classes).
   - Flexbox-inspired stack layout (`Axis`, `Justify`, `Align`, `flex_grow`, `flex_shrink`, `wrap`) alongside `MatchMode::MatchWidthOrHeight` log-weighted scaling and 9-slice border clamping.
   - Logical-property RTL layout mirroring (`direction: rtl`, mirrored horizontal anchors, margins, padding, stack/grid order, and bar fill direction, with `mirror_in_rtl: false` opt-out for crosshairs and compasses).
3. **Godot (`Control`) & O3DE (`LyShine`)**:
   - Hybrid directional gamepad navigation (`FocusGraph`): explicit per-widget neighbor links (`NavLinks { up, down, left, right, wrap }`) take priority, falling back to automatic directional half-plane cone scoring that favors perpendicular span overlap and breaks ties deterministically by widget id.
   - Non-inverting 9-slice patch generation (`compute_nine_slice_patches`) that proportionally scales corner borders when target rectangles shrink below `left + right` or `top + bottom`.
4. **Frostbite, Decima, & id Tech HUD Engineering**:
   - **Frostbite FrameGraph compositing**: `aether-hud` emits a single flat, clip-balanced, render-agnostic `DrawList` meant for a dedicated post-scene UI overlay pass (`aether-render` overlay hook) without polluting the 3D scene graph.
   - **Decima / id Tech combat legibility**: Two-stage **delayed-damage ghost health bars** (hold timer reset on burst chains, linear drain, instant snap on heal), segmented health/RPM dividers, dynamic recoil-spread crosshairs with diagonal hitmarkers, and magnetic deadzone radial weapon wheels (`RadialMenu`) snapped clockwise from 12 o'clock.
   - **Ultrawide PC ergonomics**: `AspectMode::ClampAspect { min_aspect: 1.333, max_aspect: 2.388 }` pins corner HUD clusters to a reachable 21:9/16:9 cone on 32:9 super-ultrawide displays while letting the 3D viewport span full width.
5. **WCAG 2.1 & Console Accessibility (Xbox Accessibility Guidelines / TRC)**:
   - Exact WCAG 2.1 relative luminance (`0.04045` sRGB threshold) and alpha-composited foreground/background contrast validation (`AE-HUD-0301`): `4.5:1` normal text / `3.0:1` large text (`>= 24px` or `>= 18.66px` bold) for AA, `7.0:1` / `4.5:1` for AAA, and `3.0:1` for non-text UI indicators (WCAG 1.4.11).
   - Minimum interactive touch/hit target validation (`AE-HUD-0302`): default `44x44` logical px (WCAG 2.5.5 / Apple HIG / XAG, configurable to `24x24` WCAG 2.5.8), honoring invisible `hit_padding` so lean visual art can still pass coarse touch/thumbstick ergonomics.
   - Title-safe (90% / 5% inset) and Action-safe (93% / 3.5% inset) console overscan presets merged with hardware cutout/notch insets (`Viewport.safe_insets`).

---

## Document Format (`aether.hud.v1`)

A HUD layout document is a versioned JSON file parsed via `HudDocument::from_json_str`:

```json
{
  "schema": "aether.hud.v1",
  "schema_version": 1,
  "name": "action_combat_hud",
  "scale_mode": {
    "mode": "scale_with_screen_size",
    "reference": [1920.0, 1080.0],
    "match_mode": { "kind": "shortest_side" }
  },
  "aspect_mode": { "mode": "clamp_aspect", "min_aspect": 1.333, "max_aspect": 2.388 },
  "safe_area": { "mode": "preset", "preset": "console_title_safe" },
  "theme": { "colors": {}, "fonts": {}, "classes": {} },
  "locale": { "active_locale": "en-US", "fallback_locale": "en-US", "entries": {} },
  "initial_data": { "values": {} },
  "input_map": { "bindings": {}, "prompts": {} },
  "root": { "id": "root", "kind": { "widget": "panel" }, "children": [] }
}
```

### Style Cascading Order
Styles merge deterministically from lowest to highest precedence:
1. Theme defaults (`fg.primary`, `accent.primary`)
2. `style_classes` (applied left-to-right from `ThemeSheet::classes`)
3. Inline `WidgetNode::style`
4. Active `WidgetState` override (`focused`, `hovered`, `pressed`, `disabled`, `selected`, `alert`, `custom(...)`)
5. Active `TweenEngine` visual overrides (`Opacity`, `OffsetX`, `OffsetY`, `Scale`, `RotationRad`, `ColorTween`)

---

## Widget Kit (16 Widgets)

| # | Widget (`kind.widget`) | Highlights |
| --- | --- | --- |
| 1 | `panel` | Fill, border, corner radius, 9-slice background, optional `clip_children`, Absolute/Stack/Grid child layout. |
| 2 | `label` | `loc_key`, literal template `{path:.0}` interpolation, direct `DataBinding`, wrap, RTL auto-detection, drop shadow. |
| 3 | `image` | `stretch`, `contain`, `cover` (UV crop), or `nine_slice`, tint, rotation. |
| 4 | `button` | Focusable, icon + localized label, state machine (`normal`/`hovered`/`focused`/`pressed`/`disabled`), emits `ButtonActivated`. |
| 5 | `toggle` | Focusable two-way bool switch bound to `DataStore`, emits `ToggleChanged`. |
| 6 | `slider` | Focusable two-way float slider with gamepad Left/Right step nudging + pointer drag, emits `SliderChanged`. |
| 7 | `progress_bar` | Segmented dividers, **delayed-damage ghost trail** (`ghost_delay_s`, `ghost_drain_per_sec`), directional/RTL fill, overlay template. |
| 8 | `minimap_hook` | Emits `DrawCommand::MinimapViewport` (`circle`/`rect`, zoom, player pos/heading, north-up/rotating, deterministic sorted blips). |
| 9 | `crosshair` | `cross`/`dot`/`circle`/`chevron`/`bracket`, dynamic `spread_binding`, diagonal `hit_marker_binding` ticks. |
| 10 | `damage_numbers` | Pooled floating combat numbers (`normal`/`crit`/`heal`/`shield`/`blocked`) with BackOut punch, CubicOut rise, ExpoIn fade. |
| 11 | `ability_icon` | Icon, radial cooldown sweep (`DrawCommand::RadialFill`), countdown text, charges badge, usable dim, device-aware prompt badge. |
| 12 | `inventory_grid` | `cols x rows`, internal 2D gamepad traversal with edge fall-through to `FocusGraph`, rarity frames, stack counts. |
| 13 | `tooltip` | Dynamic/localized title & body, anchors adjacent to `anchor_widget_id`, auto-clamped inside `safe_rect`. |
| 14 | `dialog_subtitle` | Portrait, speaker plate, typewriter CPS reveal, branching `DialogChoice` list, WCAG backdrop. |
| 15 | `notification_toast` | Queued toasts with severity accents (`info`/`success`/`warning`/`error`), slide/fade tweens, upward/downward stacking. |
| 16 | `radial_menu` | Deadzone + clockwise angular snapping from `StickAxis`, highlighted expanded wedge, icon/label + center hub readout. |

---

## Validation Diagnostics (`AE-HUD-*`)

Registered in `crates/aether-diag/src/codes.rs` (`HUD_CODES`) and cataloged in `docs/diag/codes.json`:

| Code | Severity | Meaning | Auto-fix hint |
| --- | --- | --- | --- |
| `AE-HUD-0001` | Error | HUD JSON failed to parse or match schema | `fix_hud_json` |
| `AE-HUD-0002` | Error | Unsupported `schema` or `schema_version` | `upgrade_hud_schema` |
| `AE-HUD-0003` | Error | Duplicate widget `id` in document tree | `dedupe_hud_ids` |
| `AE-HUD-0004` | Warning | Undefined style class or theme token | `define_hud_style` |
| `AE-HUD-0101` | Error | Bound data path missing from `DataStore` | `bind_hud_path` |
| `AE-HUD-0102` | Warning | Data binding resolved to incompatible type | `fix_hud_binding_type` |
| `AE-HUD-0103` | Warning | Missing localisation key in active locale | `add_hud_loc_key` |
| `AE-HUD-0201` | Warning | Safe-area widget extends outside `safe_rect` | `clamp_to_safe_area` (auto) |
| `AE-HUD-0202` | Warning | Same-z sibling widgets overlap | `separate_hud_widgets` |
| `AE-HUD-0203` | Error | Non-finite, negative, or inverted layout/widget bounds | `sanitize_hud_layout` (auto) |
| `AE-HUD-0301` | Warning | Foreground/background fails WCAG 2.1 contrast | `adjust_hud_contrast` (auto) |
| `AE-HUD-0302` | Warning | Interactive hit target smaller than minimum touch target | `enlarge_touch_target` (auto) |
| `AE-HUD-0401` | Error | Explicit `nav` neighbor missing or non-focusable | `fix_hud_nav_target` |
| `AE-HUD-0402` | Warning | Focusable widget unreachable from focus root via gamepad | `connect_hud_focus` |
| `AE-HUD-0501` | Error | Invalid 9-slice texture dimensions or border overflow | `fix_hud_nine_slice` |

---

## Renderer Integration Contract

The renderer consumes `DrawList` in a single overlay pass without modifying `aether-hud`:

1. Multiply logical coordinates in `DrawCommand` by `draw_list.scale_factor` to obtain physical pixels.
2. Maintain a scissor stack for `PushClip` / `PopClip` (guaranteed balanced by `DrawList::clips_balanced()`).
3. Batch `Rect`, `Image` (including expanded 9-slice patches), `Line`, and `RadialFill` (annular sector triangle strip) into the UI vertex/index stream.
4. Shape & draw `Text` using the engine's font atlas (implementing `TextMeasurer` with the same font metrics for pixel-exact wrapping).
5. Composite the minimap render target or procedural radar geometry inside `MinimapViewport.rect` masked to `shape` (`Circle` / `Rect`) and rotated by `rotation_rad`.

---

## Sample HUDs

Three complete, validated, multi-aspect sample HUD documents live in [`docs/hud/samples/`](samples/):

1. **[`action_hud.json`](samples/action_hud.json)** — Action/Combat RPG HUD: segmented health bar with delayed-damage ghost + low-HP alert pulse state machine, stamina bar, 3 ability icons with cooldown sweeps/charges/device prompts, circular minimap hook, 4-slot hotbar, dynamic crosshair, damage numbers, anchored tooltip, typewriter subtitles, toast stack, weapon wheel radial menu, plus English (`en-US`) and Arabic RTL (`ar-SA`) localisation.
2. **[`racing_hud.json`](samples/racing_hud.json)** — Racing Telemetry HUD: standing/lap/timer cluster, north-up rectangular track minimap hook, split-time toasts, gamepad-navigable pit MFD (TCS toggle, brake-bias slider, pit request button), speedometer, gear readout, 9-segment RPM bar with redline alert state machine, and 4-segment nitro bar.
3. **[`survival_hud.json`](samples/survival_hud.json)** — Survival Expedition HUD: temperature/day header, rotating compass minimap, 2x2 grid of vitals (health, hunger with starvation alert, thirst, warmth), 4x2 backpack inventory grid with anchored tooltip, radio subtitle bar, status toasts, minimalist dot crosshair, and 6-wedge quick-craft radial wheel.

All three samples are parsed, validated (0 errors, 0 warnings across 1080p, 720p handheld, 21:9, and 32:9), and snapshot-tested in `crates/aether-hud/tests/validation_and_snapshots.rs`.

---

## Known Limits & Non-Goals

- **No built-in GPU rasterizer or TrueType shaper**: `aether-hud` intentionally emits render-agnostic `DrawCommand`s and takes `&dyn TextMeasurer`. Production complex-script BiDi shaping (Arabic contextual glyph joining / HarfBuzz) belongs in the host renderer's `TextMeasurer` + text draw pass; `aether-hud` handles layout/container/alignment RTL mirroring and first-strong direction detection.
- **No dynamic rich-text inline spans or scrollable virtualization yet**: `Label` supports multiline wrapping and `{path}` templates, and containers support `clip_children`, but virtualized 10,000-row scroll views and inline color-coded rich-text spans are deferred.
- **WCAG backdrop estimation**: Over live 3D frames, contrast validation uses each widget's composited background over `theme.assumed_world_backdrop` (or `ValidationOptions::fallback_world_backdrop`) rather than sampling live framebuffer pixels.
- **Editor / MCP wiring**: Editor inspector integration and MCP tools (`hud_load`, `hud_validate`, `hud_preview_draw_list`) are proposed as follow-ups rather than mutating `aether-host` or `aether-render`.
