pub mod ai_assistant;
pub mod anim_sequencer;
pub mod app;
pub mod asset_browser;
pub mod blueprint_editor;
pub mod chrome;
mod chrome_ui;
pub mod cinema_audio_panel;
pub mod command_palette;
pub mod details_panel;
pub mod content_browser;
mod editing;
pub mod config;
pub mod console;
pub mod dock_layout;
pub mod game_ui_editor;
pub mod gizmo_ctrl;
pub mod guard;
pub mod input_bridge;
pub mod inspector;
pub mod jiggle_overlay;
pub mod material_editor;
pub mod os_integration;
pub mod outliner;
pub mod physics_chars_panel;
pub mod pie;
pub mod pipeline_bridge;
pub mod plugins_panel;
pub mod ship_porter;
pub mod shipped_view;
pub mod sound_editor;
pub mod subsystems;
pub mod templates;
pub mod terrain_tools;
pub mod keymap;
pub mod prefs_panel;
pub mod theme;
pub mod welcome;
pub mod ui;
pub mod ui_renderer;
pub mod vault_export_panel;
pub mod view_tools;
pub mod viewport;
pub mod win32_shell;
pub mod weather_panel; // WEATHER HOOK
pub mod world_vfx_panel;

pub use ai_assistant::{AiAssistantSubsystem, AiFocusField};
pub use anim_sequencer::AnimSequencerPanel;
pub use app::{
    run_capture_png, run_headless_ui_test, run_smoke_test, HeadlessFrameReport,
    HeadlessUiTestReport, StudioApp, StudioSmokeReport,
};
pub use asset_browser::{AssetBrowserState, AssetEntry};
pub use blueprint_editor::BlueprintSubsystem;
pub use chrome::{fuzzy_score, ChromeState, Drawer, UiAction, UiCommand, UI_COMMANDS};
pub use config::{
    BackendPreference, CliMode, CliOptions, GraphicsPresetPreference, PresentModePreference,
    StudioConfig,
};
pub use game_ui_editor::{GameUiDocMode, GameUiSubsystem};
pub use gizmo_ctrl::GizmoController;
pub use input_bridge::{GamepadSnapshot, InputBridge, SyntheticInputOverride};
pub use inspector::{euler_deg_to_quat, quat_to_euler_deg, InspectorState};
pub use material_editor::MaterialEditorPanel;
pub use os_integration::{
    enumerate_monitors, DropDispatchResult, DropQueue, DroppedAssetKind, FileFilter,
    MockDialogBridge, MonitorInfo, OsDialogBridge, Win32ComDialogBridge,
};
pub use outliner::{OutlinerRow, OutlinerState, PrimitiveKind};
pub use pie::{PieSubsystem, PieTelemetry, PlaySession, PlayStart};
pub use pipeline_bridge::{
    HarnessAction, PipelineAction, PipelineBridgeState, PipelinePaths, ToolManifestSummary,
    VramProfile,
};
pub use ship_porter::{export_standalone_game, ShipPorterPanel, StandaloneExportReport};
pub use subsystems::{
    AiAssistantPanelState, BlueprintEditorState, EditorSubsystem, GameUiEditorState, PieCommand,
    PieSessionState, StudioTab, SubsystemContext, WorkspaceTool,
};
pub use templates::{apply_template, GameTemplate};
pub use terrain_tools::{TerrainBrushMode, TerrainToolsPanel};
pub use ui::{PanelId, Rect, StudioLayout, StudioPalette, UiBuilder, UiHitRegion, UiInputState};
pub use ui_renderer::{
    build_ascii_atlas_r8, UiDrawBatch, UiDrawList, UiIcon, UiQuadInstance, UiRenderer,
};
pub use viewport::{
    negotiate_present_mode, window_to_output_pixel, window_to_viewport_local,
    SwapchainNegotiationReport, TearOffKind, TearOffViewport, ViewportCamera, ViewportManager,
};
pub use win32_shell::{enable_per_monitor_dpi_awareness, MouseButton, Win32Window, WindowEvent};
pub use cinema_audio_panel::{CinemaAudioPanel, CinemaAudioSubTab};
pub use dock_layout::{
    DockLayoutState, DockNode, DockPaneKind, DockSplitAxis, DockWorkspacePreset,
    FloatingWindowSpec,
};
pub use physics_chars_panel::{PhysicsCharsPanel, PhysicsCharsSubTab};
pub use vault_export_panel::{VaultExportPanel, VaultExportSubTab};
pub use weather_panel::{WeatherFrontPanel, WeatherPreviewMode}; // WEATHER HOOK
pub use world_vfx_panel::{WorldVfxPanel, WorldVfxSubTab};
