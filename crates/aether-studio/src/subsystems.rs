use crate::input_bridge::GamepadSnapshot;
use crate::ui::UiInputState;
use crate::viewport::ViewportCamera;
use aether_core::world_doc::{EntityId, SceneSnapshot, UnifiedScene};
use aether_host::HostCore;
use serde::{Deserialize, Serialize};
use std::any::Any;

/// Secondary docked workstation tool overlays inside the Viewport slot (keeps `StudioTab::ALL.len() == 5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspaceTool {
    #[default]
    None,
    MaterialGraph,
    AnimSequencer,
    TerrainFoliage,
    ShipAndPorter,
    WorldVfx,
    PhysicsChars,
    CinemaAudio,
    VaultExport,
}

impl WorkspaceTool {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "3D",
            Self::MaterialGraph => "Mat",
            Self::AnimSequencer => "Anim",
            Self::TerrainFoliage => "Terr",
            Self::ShipAndPorter => "Ship",
            Self::WorldVfx => "World",
            Self::PhysicsChars => "Phys",
            Self::CinemaAudio => "Cine+",
            Self::VaultExport => "Vault",
        }
    }
}

/// Top-level editor workspace tabs; M4.2.2 attaches specialized editors into these slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StudioTab {
    #[default]
    SceneViewport,
    BlueprintGraph,
    GameUiEditor,
    AiAssistant,
    Profiler,
}

impl StudioTab {
    pub const ALL: [Self; 5] = [
        Self::SceneViewport,
        Self::BlueprintGraph,
        Self::GameUiEditor,
        Self::AiAssistant,
        Self::Profiler,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::SceneViewport => "Viewport",
            Self::BlueprintGraph => "Blueprints",
            Self::GameUiEditor => "Game UI",
            Self::AiAssistant => "AI Chat",
            Self::Profiler => "Profiler",
        }
    }
}

/// Typed extension hook for M4.2.2 Play-In-Editor (PIE) simulation state.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PieSessionState {
    pub active: bool,
    pub paused: bool,
    pub elapsed_sec: f32,
    pub frame_count: u64,
    pub pre_pie_snapshot: Option<SceneSnapshot>,
    pub gamepad_connected: bool,
}

/// Typed extension hook for M4.2.2 Bidirectional Blueprints <-> Code editor state.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BlueprintEditorState {
    pub active_script_id: Option<String>,
    pub source_buffer: String,
    pub last_compile_ms: f64,
    pub last_diagnostics: Vec<String>,
    pub dirty: bool,
}

/// Typed extension hook for M4.2.2 Declarative Game HUD/Menu/Inventory/Dialogue editor.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GameUiEditorState {
    pub active_document_kind: String,
    pub selected_widget_id: Option<String>,
    pub preview_width: u32,
    pub preview_height: u32,
    pub dirty: bool,
}

/// Typed extension hook for M4.2.2 Multi-turn AI Chat & 1-click BYOK Asset Generator.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AiAssistantPanelState {
    pub active_session_id: Option<String>,
    pub active_provider: String,
    pub pending_prompt: String,
    pub active_asset_jobs: Vec<String>,
    pub last_status: String,
}

/// PIE lifecycle transition commands requested from UI panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PieCommand {
    Enter,
    Exit,
    TogglePause,
    StepTick,
}

/// Mutable state passed to registered [`EditorSubsystem`] implementations each frame.
pub struct SubsystemContext<'a> {
    pub host: &'a mut HostCore,
    pub selection: &'a [EntityId],
    pub primary_selection: Option<EntityId>,
    pub active_tab: StudioTab,
    pub pie: &'a mut PieSessionState,
    pub blueprint: &'a mut BlueprintEditorState,
    pub game_ui: &'a mut GameUiEditorState,
    pub ai_assistant: &'a mut AiAssistantPanelState,
    pub input: &'a UiInputState,
    pub gamepad: GamepadSnapshot,
    pub camera: &'a mut ViewportCamera,
    pub headless: bool,
    pub text_input_focused: &'a mut bool,
    pub pie_command: &'a mut Option<PieCommand>,
}

/// Clean extension trait enabling M4.2.2 subsystems to plug into `StudioApp`.
pub trait EditorSubsystem: Send {
    fn id(&self) -> &'static str;
    fn tab(&self) -> StudioTab;
    fn update(&mut self, ctx: &mut SubsystemContext<'_>, dt_sec: f32);
    fn render_panel(
        &mut self,
        ui: &mut crate::ui::UiBuilder,
        ctx: &mut SubsystemContext<'_>,
        bounds: crate::ui::Rect,
    );
    fn on_scene_reloaded(&mut self, _scene: &UnifiedScene) {}
    fn on_pie_state_changed(&mut self, _running: bool) {}
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
    }
}
