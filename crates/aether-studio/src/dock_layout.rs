//! Binary-tree docking layout engine, workspace presets, floating window specs,
//! and JSON serialization for Aether Studio.

use crate::ui::Rect;
use serde::{Deserialize, Serialize};

/// Split orientation for a [`DockNode::Split`] node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockSplitAxis {
    /// Splits left (`first`) and right (`second`) along the X axis.
    Horizontal,
    /// Splits top (`first`) and bottom (`second`) along the Y axis.
    Vertical,
}

/// Logical studio pane kinds that can occupy a docked leaf or floating window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockPaneKind {
    Viewport,
    Outliner,
    Inspector,
    AssetBrowser,
    WorldVfx,
    PhysicsChars,
    CinemaAudio,
    VaultExport,
    Profiler,
}

impl DockPaneKind {
    /// Human-readable display title for the pane.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Viewport => "Viewport",
            Self::Outliner => "Outliner",
            Self::Inspector => "Inspector",
            Self::AssetBrowser => "Asset Browser",
            Self::WorldVfx => "World & VFX",
            Self::PhysicsChars => "Physics & Characters",
            Self::CinemaAudio => "Cinema & Audio",
            Self::VaultExport => "Vault & Export",
            Self::Profiler => "Insights Profiler",
        }
    }
}

/// Recursive binary split tree describing a docked workspace layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DockNode {
    Leaf(DockPaneKind),
    Split {
        axis: DockSplitAxis,
        ratio: f32,
        first: Box<DockNode>,
        second: Box<DockNode>,
    },
}

impl DockNode {
    /// Creates a leaf node containing a single pane.
    pub fn leaf(pane: DockPaneKind) -> Self {
        Self::Leaf(pane)
    }

    /// Creates a horizontal (left / right) split node.
    pub fn split_horizontal(ratio: f32, first: Self, second: Self) -> Self {
        Self::Split {
            axis: DockSplitAxis::Horizontal,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// Creates a vertical (top / bottom) split node.
    pub fn split_vertical(ratio: f32, first: Self, second: Self) -> Self {
        Self::Split {
            axis: DockSplitAxis::Vertical,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    fn collect_rects(&self, bounds: Rect, out: &mut Vec<(DockPaneKind, Rect)>) {
        match self {
            Self::Leaf(kind) => {
                out.push((*kind, bounds));
            }
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let r = ratio.clamp(0.05, 0.95);
                let (first_rect, second_rect) = match axis {
                    DockSplitAxis::Horizontal => {
                        let w1 = (bounds.w * r).clamp(0.0, bounds.w);
                        let x2 = bounds.x + w1;
                        let w2 = (bounds.right() - x2).max(0.0);
                        (
                            Rect::new(bounds.x, bounds.y, w1, bounds.h),
                            Rect::new(x2, bounds.y, w2, bounds.h),
                        )
                    }
                    DockSplitAxis::Vertical => {
                        let h1 = (bounds.h * r).clamp(0.0, bounds.h);
                        let y2 = bounds.y + h1;
                        let h2 = (bounds.bottom() - y2).max(0.0);
                        (
                            Rect::new(bounds.x, bounds.y, bounds.w, h1),
                            Rect::new(bounds.x, y2, bounds.w, h2),
                        )
                    }
                };
                first.collect_rects(first_rect, out);
                second.collect_rects(second_rect, out);
            }
        }
    }
}

/// Specification for an undocked floating studio window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingWindowSpec {
    pub id: u32,
    pub title: String,
    pub pane: DockPaneKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Built-in studio workspace layout presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockWorkspacePreset {
    #[default]
    DefaultIde,
    LevelDesign,
    Cinematics,
    WorldBuilding,
    PerformanceProfiling,
}

impl DockWorkspacePreset {
    /// All built-in workspace presets in UI display order.
    pub const ALL: [Self; 5] = [
        Self::DefaultIde,
        Self::LevelDesign,
        Self::Cinematics,
        Self::WorldBuilding,
        Self::PerformanceProfiling,
    ];

    /// Human-readable label for preset selectors and menus.
    pub const fn label(self) -> &'static str {
        match self {
            Self::DefaultIde => "Default IDE",
            Self::LevelDesign => "Level Design",
            Self::Cinematics => "Cinematics",
            Self::WorldBuilding => "World Building",
            Self::PerformanceProfiling => "Performance Profiling",
        }
    }
}

/// Persistent docking workspace state including root split tree and floating windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockLayoutState {
    pub preset: DockWorkspacePreset,
    pub root: DockNode,
    pub floating: Vec<FloatingWindowSpec>,
}

impl Default for DockLayoutState {
    fn default() -> Self {
        Self::from_preset(DockWorkspacePreset::DefaultIde)
    }
}

impl DockLayoutState {
    /// Constructs a workspace layout from one of the built-in presets.
    pub fn from_preset(preset: DockWorkspacePreset) -> Self {
        let root = match preset {
            DockWorkspacePreset::DefaultIde => DockNode::split_horizontal(
                0.18,
                DockNode::leaf(DockPaneKind::Outliner),
                DockNode::split_vertical(
                    0.72,
                    DockNode::split_horizontal(
                        0.76,
                        DockNode::leaf(DockPaneKind::Viewport),
                        DockNode::leaf(DockPaneKind::Inspector),
                    ),
                    DockNode::leaf(DockPaneKind::AssetBrowser),
                ),
            ),
            DockWorkspacePreset::LevelDesign => DockNode::split_horizontal(
                0.20,
                DockNode::split_vertical(
                    0.55,
                    DockNode::leaf(DockPaneKind::Outliner),
                    DockNode::leaf(DockPaneKind::AssetBrowser),
                ),
                DockNode::split_horizontal(
                    0.76,
                    DockNode::leaf(DockPaneKind::Viewport),
                    DockNode::leaf(DockPaneKind::Inspector),
                ),
            ),
            DockWorkspacePreset::Cinematics => DockNode::split_vertical(
                0.68,
                DockNode::split_horizontal(
                    0.76,
                    DockNode::leaf(DockPaneKind::Viewport),
                    DockNode::leaf(DockPaneKind::Inspector),
                ),
                DockNode::split_horizontal(
                    0.70,
                    DockNode::leaf(DockPaneKind::CinemaAudio),
                    DockNode::leaf(DockPaneKind::VaultExport),
                ),
            ),
            DockWorkspacePreset::WorldBuilding => DockNode::split_horizontal(
                0.22,
                DockNode::leaf(DockPaneKind::WorldVfx),
                DockNode::split_horizontal(
                    0.72,
                    DockNode::split_vertical(
                        0.72,
                        DockNode::leaf(DockPaneKind::Viewport),
                        DockNode::leaf(DockPaneKind::AssetBrowser),
                    ),
                    DockNode::split_vertical(
                        0.55,
                        DockNode::leaf(DockPaneKind::PhysicsChars),
                        DockNode::leaf(DockPaneKind::Inspector),
                    ),
                ),
            ),
            DockWorkspacePreset::PerformanceProfiling => DockNode::split_vertical(
                0.58,
                DockNode::split_horizontal(
                    0.72,
                    DockNode::leaf(DockPaneKind::Viewport),
                    DockNode::leaf(DockPaneKind::Inspector),
                ),
                DockNode::split_horizontal(
                    0.75,
                    DockNode::leaf(DockPaneKind::Profiler),
                    DockNode::leaf(DockPaneKind::Outliner),
                ),
            ),
        };

        Self {
            preset,
            root,
            floating: Vec::new(),
        }
    }

    /// Replaces the current docking tree and floating windows with `preset`.
    pub fn set_preset(&mut self, preset: DockWorkspacePreset) {
        *self = Self::from_preset(preset);
    }

    /// Computes non-overlapping pane rectangles strictly contained inside `bounds`.
    pub fn compute_pane_rects(&self, bounds: Rect) -> Vec<(DockPaneKind, Rect)> {
        let mut rects = Vec::new();
        self.root.collect_rects(bounds, &mut rects);
        rects
    }

    /// Serializes the layout state to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a layout state from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_produce_non_overlapping_contained_rects_across_resolutions() {
        let resolutions = [(320.0_f32, 240.0_f32), (1280.0, 720.0), (3840.0, 2160.0)];

        for preset in DockWorkspacePreset::ALL {
            assert!(!preset.label().is_empty());
            let state = DockLayoutState::from_preset(preset);

            for (w, h) in resolutions {
                let bounds = Rect::new(0.0, 0.0, w, h);
                let panes = state.compute_pane_rects(bounds);
                assert!(!panes.is_empty(), "preset {preset:?} must emit panes");

                let mut total_area = 0.0_f64;
                for (idx, (kind, rect)) in panes.iter().enumerate() {
                    assert!(
                        rect.is_non_empty(),
                        "pane {kind:?} in {preset:?} at {w}x{h} must be non-empty: {rect:?}"
                    );
                    assert!(
                        bounds.contains_rect(rect, 0.01),
                        "pane {kind:?} in {preset:?} at {w}x{h} escaped bounds: {rect:?}"
                    );
                    total_area += f64::from(rect.w) * f64::from(rect.h);

                    for (other_kind, other_rect) in &panes[(idx + 1)..] {
                        assert!(
                            !rect.intersects(other_rect),
                            "panes {kind:?} and {other_kind:?} overlapped in {preset:?} at {w}x{h}"
                        );
                    }
                }

                let expected_area = f64::from(w) * f64::from(h);
                assert!(
                    (total_area - expected_area).abs() < 1.0,
                    "preset {preset:?} at {w}x{h} area mismatch: {total_area} vs {expected_area}"
                );
            }
        }
    }

    #[test]
    fn layout_state_json_round_trip_preserves_tree_and_floating_windows() {
        let mut state = DockLayoutState::from_preset(DockWorkspacePreset::DefaultIde);
        state.set_preset(DockWorkspacePreset::WorldBuilding);
        state.floating.push(FloatingWindowSpec {
            id: 42,
            title: "Detached Profiler".to_string(),
            pane: DockPaneKind::Profiler,
            x: 120.0,
            y: 80.0,
            w: 640.0,
            h: 420.0,
        });

        let json = state.to_json().expect("serialize DockLayoutState");
        let restored = DockLayoutState::from_json(&json).expect("deserialize DockLayoutState");
        assert_eq!(restored, state);
    }
}
