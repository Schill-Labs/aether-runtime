use crate::subsystems::{
    AiAssistantPanelState, EditorSubsystem, StudioTab, SubsystemContext,
};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_host::{
    mask_key, AssetGenJob, AssetGenJobStatus, AssetGenRequest, ChatRole, ChatTurnReport, HostCore,
    ProviderKind, PROVIDER_CATALOG,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::any::Any;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiFocusField {
    None,
    Prompt,
    ProviderKey,
    ProviderEndpoint,
    ProviderModel,
    AssetPrompt,
}

/// Embedded Multi-Turn AI Agent Chat, 11-Provider BYOK DPAPI Vault, & 1-Click Asset Gen (`M4.2-F7`).
pub struct AiAssistantSubsystem {
    pub focus_field: AiFocusField,
    pub selected_provider: String,
    pub selected_asset_provider: String,
    pub last_selected_vault_provider: String,
    pub selected_asset_mode: String,
    pub asset_prompt: String,
    pub key_input_buf: String,
    pub endpoint_input_buf: String,
    pub model_input_buf: String,
    pub auto_execute: bool,
    pub max_tool_rounds: usize,
    pub auto_import_assets: bool,
    pub last_turn_report: Option<ChatTurnReport>,
    pub last_asset_import_reports: Vec<Value>,
    pub accounts_snapshot: Value,
    initialized: bool,
}

impl Default for AiAssistantSubsystem {
    fn default() -> Self {
        Self::new()
    }
}

impl AiAssistantSubsystem {
    pub fn new() -> Self {
        Self {
            focus_field: AiFocusField::None,
            selected_provider: "builtin_planner".to_string(),
            selected_asset_provider: "forge3d_local".to_string(),
            last_selected_vault_provider: "openai_codex".to_string(),
            selected_asset_mode: "text_to_3d".to_string(),
            asset_prompt: "futuristic sci-fi crate".to_string(),
            key_input_buf: String::new(),
            endpoint_input_buf: String::new(),
            model_input_buf: String::new(),
            auto_execute: true,
            max_tool_rounds: 6,
            auto_import_assets: true,
            last_turn_report: None,
            last_asset_import_reports: Vec::new(),
            accounts_snapshot: Value::Null,
            initialized: false,
        }
    }

    pub fn ensure_initialized(&mut self, host: &mut HostCore, state: &mut AiAssistantPanelState) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        if state.active_provider.trim().is_empty() {
            state.active_provider = self.selected_provider.clone();
        } else {
            self.selected_provider = state.active_provider.clone();
            if self.selected_provider != "builtin_planner" {
                self.last_selected_vault_provider = self.selected_provider.clone();
            }
        }
        if state.active_session_id.is_none() {
            let sess = host.create_chat_session(
                Some("studio_default"),
                &state.active_provider,
                None,
                None,
            );
            state.active_session_id = Some(sess.session_id);
        }
        self.refresh_accounts(host);
    }

    pub fn refresh_accounts(&mut self, host: &HostCore) {
        self.accounts_snapshot = host.ai_hub().list_accounts_json();
    }

    pub fn provider_catalog_ids() -> Vec<&'static str> {
        PROVIDER_CATALOG.iter().map(|p| p.id).collect()
    }

    pub fn select_provider(&mut self, provider_id: &str, state: &mut AiAssistantPanelState) {
        let is_asset = PROVIDER_CATALOG
            .iter()
            .find(|p| p.id == provider_id)
            .is_some_and(|p| p.kind == ProviderKind::AssetGen);
        if provider_id != "builtin_planner" {
            self.last_selected_vault_provider = provider_id.to_string();
        }
        if is_asset {
            self.selected_asset_provider = provider_id.to_string();
            self.selected_asset_mode = match provider_id {
                "elevenlabs" => "sfx",
                "skybox" => "hdri_skybox",
                _ => "text_to_3d",
            }
            .to_string();
        } else {
            self.selected_provider = provider_id.to_string();
            state.active_provider = provider_id.to_string();
        }
        state.last_status = format!("Selected provider: {provider_id}");
    }

    /// Sign in a BYOK provider using DPAPI-encrypted `AiHub` vault and IMMEDIATELY clear
    /// `self.key_input_buf` so plaintext credentials never linger in UI state.
    pub fn sign_in_provider(
        &mut self,
        host: &mut HostCore,
        provider_id: &str,
        api_key: &str,
        endpoint: Option<&str>,
        model: Option<&str>,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let masked = if api_key.trim().is_empty() {
            "none".to_string()
        } else {
            mask_key(api_key)
        };
        let res = host.ai_hub_mut().sign_in(
            provider_id,
            api_key,
            endpoint.filter(|s| !s.trim().is_empty()),
            model.filter(|s| !s.trim().is_empty()),
        );
        self.key_input_buf.clear();
        let val = res?;
        self.refresh_accounts(host);
        state.last_status = format!("Signed in {provider_id} ({masked})");
        Ok(val)
    }

    pub fn sign_out_provider(
        &mut self,
        host: &mut HostCore,
        provider_id: &str,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let val = host.ai_hub_mut().sign_out(provider_id)?;
        self.refresh_accounts(host);
        state.last_status = format!("Signed out {provider_id}");
        Ok(val)
    }

    pub fn check_provider_balance(
        &mut self,
        host: &mut HostCore,
        provider_id: &str,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let val = host.ai_hub_mut().check_balance(provider_id)?;
        self.refresh_accounts(host);
        state.last_status = format!("Checked balance for {provider_id}");
        Ok(val)
    }

    pub fn new_chat_session(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
    ) -> String {
        let sess = host.create_chat_session(None, &self.selected_provider, None, None);
        let sid = sess.session_id.clone();
        state.active_session_id = Some(sid.clone());
        state.last_status = format!("New chat session {sid}");
        sid
    }

    pub fn send_chat_prompt(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
    ) -> Result<ChatTurnReport, String> {
        self.ensure_initialized(host, state);
        let prompt = state.pending_prompt.trim().to_string();
        if prompt.is_empty() {
            return Err("chat prompt is empty".to_string());
        }
        let sid = state
            .active_session_id
            .clone()
            .unwrap_or_else(|| self.new_chat_session(host, state));
        let provider = if self.selected_provider.trim().is_empty() {
            None
        } else {
            Some(self.selected_provider.as_str())
        };
        let report = host.send_chat_turn(
            &sid,
            provider,
            &prompt,
            self.auto_execute,
            self.max_tool_rounds.max(1),
        )?;
        state.pending_prompt.clear();
        state.last_status = format!(
            "Turn {} ({} tool calls, {} rounds{})",
            if report.ok { "OK" } else { "ERR" },
            report.tool_calls.len(),
            report.rounds,
            if report.fallback { ", fallback" } else { "" }
        );
        self.last_turn_report = Some(report.clone());
        Ok(report)
    }

    pub fn rollback_chat_turn(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let sid = state
            .active_session_id
            .as_deref()
            .ok_or_else(|| "no active chat session".to_string())?;
        let val = host.rollback_chat_turn(sid)?;
        state.last_status = format!("Rolled back chat turn ({sid})");
        Ok(val)
    }

    pub fn abort_chat_session(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let sid = state
            .active_session_id
            .as_deref()
            .ok_or_else(|| "no active chat session".to_string())?;
        let val = host.abort_chat_session(sid)?;
        state.last_status = format!("Aborted chat session ({sid})");
        Ok(val)
    }

    pub fn clear_chat_session(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
    ) -> bool {
        let Some(sid) = state.active_session_id.as_deref() else {
            return false;
        };
        let ok = host.session_mut().chat_manager_mut().clear_session(sid);
        state.last_status = if ok {
            format!("Cleared chat ({sid})")
        } else {
            "Nothing to clear".to_string()
        };
        ok
    }

    pub fn start_asset_generation(
        &mut self,
        host: &mut HostCore,
        state: &mut AiAssistantPanelState,
        pos: [f32; 3],
    ) -> Result<String, String> {
        let req = AssetGenRequest {
            provider: self.selected_asset_provider.clone(),
            prompt: self.asset_prompt.clone(),
            mode: self.selected_asset_mode.clone(),
            pos,
            auto_import: self.auto_import_assets,
            ..Default::default()
        };
        let job_id = host.start_asset_generation(req)?;
        state.active_asset_jobs.push(job_id.clone());
        state.last_status = format!(
            "Started {} job {}",
            self.selected_asset_provider, job_id
        );
        Ok(job_id)
    }

    pub fn import_asset_job(
        &mut self,
        host: &mut HostCore,
        job_id: &str,
        state: &mut AiAssistantPanelState,
    ) -> Result<Value, String> {
        let val = host.import_completed_asset(job_id)?;
        state.last_status = format!("Imported asset job {job_id}");
        self.last_asset_import_reports.push(val.clone());
        Ok(val)
    }

    pub fn poll_jobs(&mut self, host: &mut HostCore, state: &mut AiAssistantPanelState) -> Vec<Value> {
        let imported = host.tick_asset_jobs();
        if !imported.is_empty() {
            state.last_status = format!("Auto-imported {} asset(s)", imported.len());
            self.last_asset_import_reports.extend(imported.iter().cloned());
        }
        imported
    }
}

impl EditorSubsystem for AiAssistantSubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_ai_assistant"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::AiAssistant
    }

    fn update(&mut self, ctx: &mut SubsystemContext<'_>, _dt_sec: f32) {
        self.ensure_initialized(ctx.host, ctx.ai_assistant);
        if !ctx.pie.active {
            let _ = self.poll_jobs(ctx.host, ctx.ai_assistant);
        }

        if ctx.active_tab == StudioTab::AiAssistant && self.focus_field != AiFocusField::None {
            *ctx.text_input_focused = true;
            let target_buf: &mut String = match self.focus_field {
                AiFocusField::Prompt => &mut ctx.ai_assistant.pending_prompt,
                AiFocusField::ProviderKey => &mut self.key_input_buf,
                AiFocusField::ProviderEndpoint => &mut self.endpoint_input_buf,
                AiFocusField::ProviderModel => &mut self.model_input_buf,
                AiFocusField::AssetPrompt => &mut self.asset_prompt,
                AiFocusField::None => return,
            };
            for &ch in &ctx.input.typed_chars {
                if !ch.is_control() {
                    target_buf.push(ch);
                }
            }
            if ctx.input.backspace {
                target_buf.pop();
            }
            if ctx.input.enter && self.focus_field == AiFocusField::Prompt && !ctx.pie.active {
                let _ = self.send_chat_prompt(ctx.host, ctx.ai_assistant);
            }
        }
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        self.ensure_initialized(ctx.host, ctx.ai_assistant);
        let pad = 6.0;
        let bar_y = bounds.y + pad;
        let btn_h = 20.0;
        if bar_y + btn_h > bounds.bottom() {
            return;
        }

        // Row 1: Chat & Asset & Vault actions
        let mut bx = bounds.x + pad;
        let top_btns = [
            ("ai.chat.new", "New", 44.0, false),
            ("ai.chat.send", "Send", 52.0, false),
            ("ai.chat.rollback", "Rollback", 72.0, false),
            ("ai.chat.abort", "Abort", 54.0, false),
            ("ai.chat.clear", "Clear", 54.0, false),
            ("ai.asset.generate", "Gen Asset", 82.0, false),
            ("ai.vault.sign_in", "Sign In", 64.0, false),
            ("ai.vault.sign_out", "Sign Out", 72.0, false),
            ("ai.vault.balance", "Balance", 66.0, false),
        ];
        for (id, label, bw, active) in top_btns {
            if bx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                id,
                Rect::new(bx, bar_y, bw, btn_h),
                label,
                active,
            ) {
                match id {
                    "ai.chat.new" => {
                        self.new_chat_session(ctx.host, ctx.ai_assistant);
                    }
                    "ai.chat.send" if !ctx.pie.active => {
                        let _ = self.send_chat_prompt(ctx.host, ctx.ai_assistant);
                    }
                    "ai.chat.rollback" if !ctx.pie.active => {
                        let _ = self.rollback_chat_turn(ctx.host, ctx.ai_assistant);
                    }
                    "ai.chat.abort" => {
                        let _ = self.abort_chat_session(ctx.host, ctx.ai_assistant);
                    }
                    "ai.chat.clear" => {
                        self.clear_chat_session(ctx.host, ctx.ai_assistant);
                    }
                    "ai.asset.generate" if !ctx.pie.active => {
                        let _ = self.start_asset_generation(
                            ctx.host,
                            ctx.ai_assistant,
                            [0.0, 0.5, 0.0],
                        );
                    }
                    "ai.vault.sign_in" => {
                        let target_prov = self.selected_target_provider_for_vault();
                        let key = self.key_input_buf.clone();
                        let ep = self.endpoint_input_buf.clone();
                        let model = self.model_input_buf.clone();
                        let _ = self.sign_in_provider(
                            ctx.host,
                            &target_prov,
                            &key,
                            Some(ep.as_str()),
                            Some(model.as_str()),
                            ctx.ai_assistant,
                        );
                    }
                    "ai.vault.sign_out" => {
                        let target_prov = self.selected_target_provider_for_vault();
                        let _ = self.sign_out_provider(ctx.host, &target_prov, ctx.ai_assistant);
                    }
                    "ai.vault.balance" => {
                        let target_prov = self.selected_target_provider_for_vault();
                        let _ = self.check_provider_balance(
                            ctx.host,
                            &target_prov,
                            ctx.ai_assistant,
                        );
                    }
                    _ => {}
                }
            }
            bx += bw + 4.0;
        }

        // Row 2: 11-Provider selector chips + builtin_planner
        let row2_y = bar_y + btn_h + 4.0;
        if row2_y + btn_h <= bounds.bottom() - pad {
            let mut px = bounds.x + pad;
            let planner_w = 64.0;
            if px + planner_w <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "ai.prov.builtin_planner",
                    Rect::new(px, row2_y, planner_w, btn_h),
                    "Planner",
                    self.selected_provider == "builtin_planner",
                )
            {
                self.select_provider("builtin_planner", ctx.ai_assistant);
            }
            px += planner_w + 3.0;

            for spec in PROVIDER_CATALOG {
                let short = short_provider_label(spec.id);
                let bw = (short.len() as f32 * 8.0 + 12.0).clamp(48.0, 84.0);
                if px + bw > bounds.right() - pad {
                    break;
                }
                let active = self.selected_provider == spec.id
                    || self.selected_asset_provider == spec.id;
                if ui.button(
                    PanelId::Viewport,
                    &format!("ai.prov.{}", spec.id),
                    Rect::new(px, row2_y, bw, btn_h),
                    short,
                    active,
                ) {
                    self.select_provider(spec.id, ctx.ai_assistant);
                }
                px += bw + 3.0;
            }
        }

        // Row 3: Focusable Prompt & BYOK input fields
        let row3_y = row2_y + btn_h + 4.0;
        let body_y = if row3_y + btn_h + 4.0 <= bounds.bottom() - pad {
            let mut fx = bounds.x + pad;
            let prompt_w = ((bounds.w - pad * 4.0) * 0.48).clamp(80.0, 420.0);
            if fx + prompt_w <= bounds.right() - pad {
                let label = if ctx.ai_assistant.pending_prompt.is_empty() {
                    "Prompt: <type...>"
                } else {
                    "Prompt"
                };
                if ui.button(
                    PanelId::Viewport,
                    "ai.focus.prompt",
                    Rect::new(fx, row3_y, prompt_w, btn_h),
                    label,
                    self.focus_field == AiFocusField::Prompt,
                ) {
                    self.focus_field = AiFocusField::Prompt;
                }
                fx += prompt_w + 4.0;
            }
            let key_w = 110.0;
            if fx + key_w <= bounds.right() - pad {
                let key_lbl = if self.key_input_buf.is_empty() {
                    "Key: <empty>"
                } else {
                    "Key: ****"
                };
                if ui.button(
                    PanelId::Viewport,
                    "ai.focus.key",
                    Rect::new(fx, row3_y, key_w, btn_h),
                    key_lbl,
                    self.focus_field == AiFocusField::ProviderKey,
                ) {
                    self.focus_field = AiFocusField::ProviderKey;
                }
                fx += key_w + 4.0;
            }
            let asset_w = 120.0;
            if fx + asset_w <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "ai.focus.asset_prompt",
                    Rect::new(fx, row3_y, asset_w, btn_h),
                    "Asset Prompt",
                    self.focus_field == AiFocusField::AssetPrompt,
                )
            {
                self.focus_field = AiFocusField::AssetPrompt;
            }
            row3_y + btn_h + 6.0
        } else {
            row2_y + btn_h + 6.0
        };

        let body_h = bounds.bottom() - body_y - pad;
        if body_h < 28.0 || bounds.w < 120.0 {
            return;
        }

        let left_w = ((bounds.w - pad * 3.0) * 0.58).max(80.0);
        let right_x = bounds.x + pad + left_w + pad;
        let right_w = (bounds.right() - pad - right_x).max(50.0);
        let chat_rect = Rect::new(bounds.x + pad, body_y, left_w, body_h);
        let side_rect = Rect::new(right_x, body_y, right_w, body_h);

        // Chat transcript & tool trace box
        ui.draw.push_rect(
            [chat_rect.x, chat_rect.y, chat_rect.w, chat_rect.h],
            ui.palette.bg_panel,
            ui.palette.border,
            1.0,
            4.0,
        );
        let max_chars = ((chat_rect.w - 14.0) / 7.5).max(8.0) as usize;
        let hdr = format!(
            "Agent ({}) | {}",
            self.selected_provider, ctx.ai_assistant.last_status
        );
        ui.label(
            chat_rect.x + 6.0,
            chat_rect.y + 4.0,
            ui.palette.accent_cyan,
            &hdr.chars().take(max_chars).collect::<String>(),
        );

        let mut ty = chat_rect.y + 22.0;
        if !ctx.ai_assistant.pending_prompt.is_empty() && ty + 16.0 < chat_rect.bottom() {
            let line = format!("> {}", ctx.ai_assistant.pending_prompt);
            ui.label(
                chat_rect.x + 6.0,
                ty,
                ui.palette.accent_amber,
                &line.chars().take(max_chars).collect::<String>(),
            );
            ty += 18.0;
        }

        if let Some(sid) = ctx.ai_assistant.active_session_id.as_deref() {
            if let Some(sess) = ctx.host.chat_session(sid) {
                let start = sess.messages.len().saturating_sub(10);
                for msg in &sess.messages[start..] {
                    if ty + 16.0 > chat_rect.bottom() - 4.0 {
                        break;
                    }
                    let prefix = match msg.role {
                        ChatRole::User => "USR",
                        ChatRole::Assistant => "AST",
                        ChatRole::Tool => "TLS",
                        ChatRole::System => "SYS",
                    };
                    let color = match msg.role {
                        ChatRole::User => ui.palette.text_primary,
                        ChatRole::Assistant => ui.palette.accent_cyan,
                        ChatRole::Tool => ui.palette.accent_amber,
                        ChatRole::System => ui.palette.text_muted,
                    };
                    let text = format!("[{prefix}] {}", msg.content.replace('\n', " "));
                    ui.label(
                        chat_rect.x + 6.0,
                        ty,
                        color,
                        &text.chars().take(max_chars).collect::<String>(),
                    );
                    ty += 16.0;
                }
            }
        }

        // Right box: 11-Provider Vault Status + Async Asset Gen Jobs
        ui.draw.push_rect(
            [side_rect.x, side_rect.y, side_rect.w, side_rect.h],
            ui.palette.bg_panel,
            ui.palette.border,
            1.0,
            4.0,
        );
        let side_chars = ((side_rect.w - 14.0) / 7.5).max(8.0) as usize;
        ui.label(
            side_rect.x + 6.0,
            side_rect.y + 4.0,
            ui.palette.accent_cyan,
            &format!("Asset Gen: {} ({})", self.selected_asset_provider, self.selected_asset_mode)
                .chars()
                .take(side_chars)
                .collect::<String>(),
        );

        let mut sy = side_rect.y + 24.0;
        if let Some(arr) = self.accounts_snapshot.get("providers").and_then(Value::as_array) {
            for p in arr.iter().take(11) {
                if sy + 16.0 > side_rect.bottom() - 48.0 {
                    break;
                }
                let id = p["id"].as_str().unwrap_or("");
                let signed = p["signed_in"].as_bool().unwrap_or(false);
                let masked = p["masked_key"].as_str().unwrap_or("-");
                let status = if signed { "READY" } else { "NO_KEY" };
                let line = format!("{id}: {status} ({masked})");
                ui.label(
                    side_rect.x + 6.0,
                    sy,
                    if signed {
                        [0.35, 0.90, 0.45, 1.0]
                    } else {
                        ui.palette.text_muted
                    },
                    &line.chars().take(side_chars).collect::<String>(),
                );
                sy += 15.0;
            }
        }

        let job_ids = ctx.ai_assistant.active_asset_jobs.clone();
        for (idx, jid) in job_ids.iter().rev().take(4).enumerate() {
            if sy + 20.0 > side_rect.bottom() - 4.0 {
                break;
            }
            let job_opt: Option<AssetGenJob> = ctx.host.poll_asset_job(jid);
            let status_txt = match job_opt.as_ref().map(|j| &j.status) {
                Some(AssetGenJobStatus::Queued) => "Queued",
                Some(AssetGenJobStatus::Submitting) => "Submitting",
                Some(AssetGenJobStatus::Polling { .. }) => "Polling",
                Some(AssetGenJobStatus::Downloading { .. }) => "Downloading",
                Some(AssetGenJobStatus::ReadyToImport { .. }) => "Ready",
                Some(AssetGenJobStatus::Imported { .. }) => "Imported",
                Some(AssetGenJobStatus::Failed { .. }) => "Failed",
                None => "Unknown",
            };
            if matches!(
                job_opt.as_ref().map(|j| &j.status),
                Some(AssetGenJobStatus::ReadyToImport { .. })
            ) && side_rect.w >= 110.0
            {
                let bw = (side_rect.w - 12.0).min(160.0);
                if ui.button(
                    PanelId::Viewport,
                    &format!("ai.asset.import.{idx}"),
                    Rect::new(side_rect.x + 6.0, sy, bw, 18.0),
                    &format!("Import {jid}"),
                    false,
                ) && !ctx.pie.active
                {
                    let _ = self.import_asset_job(ctx.host, jid, ctx.ai_assistant);
                }
                sy += 20.0;
            } else {
                let line = format!("{jid}: {status_txt}");
                ui.label(
                    side_rect.x + 6.0,
                    sy,
                    ui.palette.text_primary,
                    &line.chars().take(side_chars).collect::<String>(),
                );
                sy += 16.0;
            }
        }
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

impl AiAssistantSubsystem {
    pub fn selected_target_provider_for_vault(&self) -> String {
        self.last_selected_vault_provider.clone()
    }
}

fn short_provider_label(id: &str) -> &'static str {
    match id {
        "openai_codex" => "OpenAI",
        "anthropic_claude" => "Claude",
        "google_gemini" => "Gemini",
        "antigravity" => "AG-MCP",
        "local_ollama" => "Ollama",
        "meshy" => "Meshy",
        "tripo" => "Tripo",
        "rodin" => "Rodin",
        "elevenlabs" => "11Labs",
        "skybox" => "Skybox",
        "forge3d_local" => "Forge3D",
        _ => "Prov",
    }
}
