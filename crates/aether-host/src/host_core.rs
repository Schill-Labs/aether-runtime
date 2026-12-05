//! High-level M4 embedding facade (`HostCore`) over `NativeAgentSession`,
//! `UnifiedBridge`, `McpDispatcher`, `AiHub`, multi-turn `AgentChatSession`, and
//! non-blocking BYOK `AssetGenManager`.

use crate::ai_hub::{
    AgentChatSession, AiHub, AssetGenJob, AssetGenRequest, ChatTurnReport,
};
use crate::app::{AppConfig, NativeAgentSession};
use crate::unified_bridge::UnifiedBridge;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Clean Rust API facade for M4's native desktop editor (`aether-studio.exe`) and
/// in-process embedders.
pub struct HostCore {
    session: NativeAgentSession,
    /// Labels of the open transactions, innermost last.
    tx_labels: Vec<String>,
}

impl HostCore {
    /// Open a native host session using default OS vault/cache paths.
    pub fn open(config: AppConfig) -> Result<Self, String> {
        let session = NativeAgentSession::open(config)?;
        Ok(Self {
            session,
            tx_labels: Vec::new(),
        })
    }

    /// Open a native host session using isolated `vault_path` and `cache_dir` (recommended for tests).
    pub fn open_with_paths(
        config: AppConfig,
        vault_path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let mut session = NativeAgentSession::open(config)?;
        session.set_ai_hub_paths(
            vault_path.as_ref().to_path_buf(),
            cache_dir.as_ref().to_path_buf(),
            true,
        );
        Ok(Self {
            session,
            tx_labels: Vec::new(),
        })
    }

    /// Open an offline-only host session with isolated `vault_path` and `cache_dir`.
    pub fn open_offline_with_paths(
        config: AppConfig,
        vault_path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let mut session = NativeAgentSession::open(config)?;
        session.set_ai_hub_paths(
            vault_path.as_ref().to_path_buf(),
            cache_dir.as_ref().to_path_buf(),
            false,
        );
        Ok(Self {
            session,
            tx_labels: Vec::new(),
        })
    }

    /// Open a host session whose offscreen renderer is created on first use, for hosts that draw
    /// through their own viewport renderer. `online` allows the AI hub to reach the network.
    pub fn open_lazy_renderer(
        config: AppConfig,
        paths: Option<(PathBuf, PathBuf)>,
        online: bool,
    ) -> Result<Self, String> {
        let mut session = NativeAgentSession::open_lazy_renderer(config)?;
        if let Some((vault_path, cache_dir)) = paths {
            session.set_ai_hub_paths(vault_path, cache_dir, online);
        }
        Ok(Self {
            session,
            tx_labels: Vec::new(),
        })
    }

    pub fn session(&self) -> &NativeAgentSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut NativeAgentSession {
        &mut self.session
    }

    pub fn into_session(self) -> NativeAgentSession {
        self.session
    }

    pub fn unified(&self) -> &UnifiedBridge {
        self.session.unified_bridge()
    }

    pub fn unified_mut(&mut self) -> &mut UnifiedBridge {
        self.session.unified_bridge_mut()
    }

    pub fn ai_hub(&self) -> &AiHub {
        self.session.ai_hub()
    }

    pub fn ai_hub_mut(&mut self) -> &mut AiHub {
        self.session.ai_hub_mut()
    }

    pub fn plugins(&self) -> &aether_core::plugin::PluginRegistry {
        self.session.plugins()
    }

    pub fn plugins_mut(&mut self) -> &mut aether_core::plugin::PluginRegistry {
        self.session.plugins_mut()
    }

    /// Tick every active plugin once against the live scene.
    pub fn tick_plugins(&mut self, dt_sec: f32) {
        self.session.tick_plugins(dt_sec);
    }

    pub fn license(&self) -> &crate::license::LicenseManager {
        self.session.license()
    }

    pub fn license_mut(&mut self) -> &mut crate::license::LicenseManager {
        self.session.license_mut()
    }

    /// Dispatch any strict-schema-validated MCP tool in-process.
    pub fn call_tool(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.session.call_tool(tool, args)
    }

    /// Run an editor command that a person gave through the editor's interface. Unlike
    /// [`HostCore::call_tool`], which agents use, its paths may point anywhere the person chose.
    pub fn user_editor_command(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.session.set_trusted_paths(true);
        let tool = format!("{}{name}", crate::editor_commands::TOOL_PREFIX);
        let result = self.session.call_tool(&tool, args);
        self.session.set_trusted_paths(false);
        result
    }

    /// Begin a transactional edit over `UnifiedScene` + host/GPU auxiliary state.
    pub fn begin_tx(&mut self, label: &str) -> Result<u64, String> {
        // Anything written before this transaction is its own undo step.
        self.record_edits("edit");
        let res = self.session.call_tool("begin_tx", json!({ "label": label }))?;
        let id = res["tx_id"]
            .as_u64()
            .ok_or_else(|| "begin_tx response missing integer tx_id".to_string())?;
        self.tx_labels.push(label.to_string());
        Ok(id)
    }

    /// Commit an active transaction into a single undo entry.
    pub fn commit_tx(&mut self, tx_id: u64) -> Result<Value, String> {
        let result = self.session.call_tool("commit", json!({ "tx_id": tx_id }))?;
        let label = self.tx_labels.pop().unwrap_or_else(|| "edit".to_string());
        self.record_edits(&label);
        Ok(result)
    }

    /// Roll back an active transaction, restoring `UnifiedScene` and GPU state.
    pub fn rollback_tx(&mut self, tx_id: u64) -> Result<Value, String> {
        let result = self.session.call_tool("rollback", json!({ "tx_id": tx_id }))?;
        self.tx_labels.pop();
        Ok(result)
    }

    /// Record writes made to the scene outside the editor commands as one entry in the editor's
    /// undo history. Does nothing inside a transaction.
    fn record_edits(&mut self, label: &str) {
        let bridge = self.session.unified_bridge_mut();
        bridge.editor.absorb_external(&bridge.scene, label);
    }

    /// Undo the most recent committed transaction of the older transaction stack.
    ///
    /// Deprecated for editing: use `call_tool("ed_undo", ..)`, which covers every editor command.
    /// Kept because only this stack restores the lights, sky and mesh state of a transaction; the
    /// editor history sees the scene change it makes and records it as one more step.
    pub fn undo(&mut self) -> Result<Value, String> {
        self.session.call_tool("unified_undo", json!({}))
    }

    /// Redo the most recently undone transaction. Deprecated for editing: use `ed_redo`.
    pub fn redo(&mut self) -> Result<Value, String> {
        self.session.call_tool("unified_redo", json!({}))
    }

    /// Return the live engine introspection snapshot.
    pub fn introspect_json(&mut self) -> Value {
        self.session.introspect_json()
    }

    /// Synchronize `UnifiedScene` diffs to `aether-render` GPU buffers.
    pub fn sync_scene_to_gpu(&mut self) -> Result<(), String> {
        self.session.sync_scene_to_gpu()
    }

    // ------------------------------------------------------------------------
    // Multi-turn Agentic Chat Facade (`M3-F10`)
    // ------------------------------------------------------------------------

    pub fn create_chat_session(
        &mut self,
        session_id: Option<&str>,
        provider: &str,
        model: Option<&str>,
        system_prompt: Option<&str>,
    ) -> AgentChatSession {
        self.session
            .chat_manager_mut()
            .create_session(session_id, provider, model, system_prompt)
    }

    pub fn list_chat_sessions(&self) -> Vec<&AgentChatSession> {
        self.session.chat_manager().list_sessions()
    }

    pub fn chat_session(&self, session_id: &str) -> Option<&AgentChatSession> {
        self.session.chat_manager().get_session(session_id)
    }

    pub fn send_chat_turn(
        &mut self,
        session_id: &str,
        provider: Option<&str>,
        prompt: &str,
        auto_execute: bool,
        max_tool_rounds: usize,
    ) -> Result<ChatTurnReport, String> {
        let val = self.session.run_agent_chat_turn(
            Some(session_id),
            provider,
            None,
            None,
            prompt,
            None,
            auto_execute,
            max_tool_rounds.max(1),
            true,
            true,
        )?;
        Ok(ChatTurnReport {
            ok: val["ok"].as_bool().unwrap_or(false),
            session_id: val["session_id"]
                .as_str()
                .unwrap_or(session_id)
                .to_string(),
            provider: val["provider"]
                .as_str()
                .unwrap_or("builtin_planner")
                .to_string(),
            model: val["model"].as_str().unwrap_or("").to_string(),
            mode: val["mode"].as_str().unwrap_or("").to_string(),
            fallback: val["fallback"].as_bool().unwrap_or(false),
            fallback_reason: val["fallback_reason"].as_str().map(ToString::to_string),
            reply: val["reply"].as_str().unwrap_or("").to_string(),
            tool_calls: val["tool_calls"].as_array().cloned().unwrap_or_default(),
            executed_tools: val["executed_tools"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
            rounds: val["rounds"].as_u64().unwrap_or(1) as usize,
            message_count: val["message_count"].as_u64().unwrap_or(0) as usize,
            tx_id: val["tx_id"].as_u64(),
            rolled_back: val["rolled_back"].as_bool().unwrap_or(false),
            aborted: val["aborted"].as_bool().unwrap_or(false),
        })
    }

    pub fn abort_chat_session(&mut self, session_id: &str) -> Result<Value, String> {
        self.session.abort_or_rollback_chat_session(session_id, true)
    }

    pub fn rollback_chat_turn(&mut self, session_id: &str) -> Result<Value, String> {
        self.session
            .abort_or_rollback_chat_session(session_id, false)
    }

    pub fn delete_chat_session(&mut self, session_id: &str) -> bool {
        self.session.chat_manager_mut().delete_session(session_id)
    }

    // ------------------------------------------------------------------------
    // Async BYOK Asset Generation Facade (`M3-F11`)
    // ------------------------------------------------------------------------

    pub fn start_asset_generation(&mut self, req: AssetGenRequest) -> Result<String, String> {
        let hub = self.session.ai_hub().clone();
        self.session.asset_manager().start_job(&hub, req)
    }

    pub fn poll_asset_job(&self, job_id: &str) -> Option<AssetGenJob> {
        self.session.asset_manager().job(job_id)
    }

    pub fn import_completed_asset(&mut self, job_id: &str) -> Result<Value, String> {
        self.session.import_completed_asset_job(job_id)
    }

    pub fn tick_asset_jobs(&mut self) -> Vec<Value> {
        self.session.tick_asset_jobs()
    }
}
