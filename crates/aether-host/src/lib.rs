#![recursion_limit = "256"]

pub mod agent_eyes;
pub mod agent_playtest;
pub mod agent_world;
pub mod ai_hub;
pub mod app;
pub mod asset_import;
pub mod asset_orchestrator;
pub mod assetkit;
pub mod content;
pub mod crash_capture;
pub mod data_building_tools;
pub mod editor;
pub mod editor_commands;
pub mod game_port;
pub mod host_core;
pub mod hot_reload;
pub mod jpeg;
pub(crate) mod lazy_renderer;
pub mod license;
pub mod chaos_tools;
pub mod mcp_schemas;
pub mod orb_rush;
pub mod pipeline_tools; // agent tools for inspect, validate, fix, plan, gameready, cook
pub mod profiler;
pub mod project_porter;
pub mod ptex_import;
pub mod quest_tools; // QUEST HOOK: flag, quest and Director agent tools
pub mod shipped;
pub mod studio;
pub mod ui_input_audio_tools;
pub mod unified_bridge;
pub mod unreal_suite_tools;
pub mod visual_gate;
pub mod ws_viewport;

pub use aether_core::world_doc::{
    EntityId, MaterialId, SceneTransaction, Transform, TxId, UnifiedEntity, UnifiedScene,
};
pub use ai_hub::{
    default_ai_accounts_path, find_provider, mask_key, sanitize_filename, AgentChatManager,
    AgentChatSession, AiHub, AssetGenJob, AssetGenJobStatus, AssetGenManager, AssetGenRequest,
    AssetKind, ChatMessage, ChatRole, ChatToolCall, ChatToolResult, ChatTurnReport, ProviderKind,
    ProviderSpec, PROVIDER_CATALOG,
};
pub use app::{
    handle_mcp_message, mcp_tool_definitions, serve_http, serve_mcp, serve_stdio, write_rgba8_png,
    AppConfig, NativeAgentSession,
};
pub use host_core::HostCore;
pub use mcp_schemas::McpDispatcher;
pub use unified_bridge::{MaterialPresetInfo, SceneSourceMode, UnifiedBridge, UnifiedSession};
