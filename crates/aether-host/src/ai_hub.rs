//! Unified AI Agent & 3D Asset Provider Hub (BYOK — Sign-In & Use User's Own Credits).
//!
//! - Stores provider credentials locally in `%LOCALAPPDATA%/AetherEngine/ai_accounts.json`
//!   (or `~/.config/aether-engine/ai_accounts.json` on Unix).
//! - NEVER emits raw API keys in JSON responses, tool outputs, or error messages.
//! - Uses `std`, `serde_json`, and `curl`/`curl.exe` for zero-extra-crate HTTPS calls.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_FORGE3D_DIR: &str = r"C:\Users\mikes\Projects\forge3d";
const HTTP_STATUS_MARKER: &str = "\n__AETHER_HTTP_STATUS__:";

/// High-level provider category inside the AI Studio Hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    CodingAgent,
    AssetGen,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CodingAgent => "coding_agent",
            Self::AssetGen => "asset_gen",
        }
    }
}

/// Static catalog entry for a supported AI coding agent or 3D/audio asset provider.
#[derive(Debug, Clone, Copy)]
pub struct ProviderSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProviderKind,
    pub default_model: &'static str,
    pub default_base_url: &'static str,
    pub env_var: Option<&'static str>,
    pub signin_url: &'static str,
    pub requires_key: bool,
    pub capabilities: &'static [&'static str],
}

/// Built-in 11-provider catalog spanning Coding/Engine Agents and 3D/Audio Asset AI.
pub const PROVIDER_CATALOG: &[ProviderSpec] = &[
    // Coding / Engine Agents
    ProviderSpec {
        id: "openai_codex",
        name: "OpenAI / Codex",
        kind: ProviderKind::CodingAgent,
        default_model: "gpt-5.2-codex",
        default_base_url: "https://api.openai.com/v1",
        env_var: Some("OPENAI_API_KEY"),
        signin_url: "https://platform.openai.com/api-keys",
        requires_key: true,
        capabilities: &["agent_plan", "code_gen", "tool_calling"],
    },
    ProviderSpec {
        id: "anthropic_claude",
        name: "Anthropic / Claude",
        kind: ProviderKind::CodingAgent,
        default_model: "claude-sonnet-4-5",
        default_base_url: "https://api.anthropic.com/v1",
        env_var: Some("ANTHROPIC_API_KEY"),
        signin_url: "https://console.anthropic.com/settings/keys",
        requires_key: true,
        capabilities: &["agent_plan", "code_gen", "tool_calling"],
    },
    ProviderSpec {
        id: "google_gemini",
        name: "Google / Gemini",
        kind: ProviderKind::CodingAgent,
        default_model: "gemini-2.5-pro",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        env_var: Some("GEMINI_API_KEY"),
        signin_url: "https://aistudio.google.com/apikey",
        requires_key: true,
        capabilities: &["agent_plan", "code_gen", "tool_calling"],
    },
    ProviderSpec {
        id: "antigravity",
        name: "Antigravity Native MCP",
        kind: ProviderKind::CodingAgent,
        default_model: "mcp-native",
        default_base_url: "stdio://aether-host --mcp",
        env_var: None,
        signin_url: "https://antigravity.dev",
        requires_key: false,
        capabilities: &["native_mcp", "agent_plan", "tool_calling"],
    },
    ProviderSpec {
        id: "local_ollama",
        name: "Local Ollama / OpenAI-Compatible",
        kind: ProviderKind::CodingAgent,
        default_model: "qwen2.5-coder:14b",
        default_base_url: "http://127.0.0.1:11434/v1",
        env_var: None,
        signin_url: "https://ollama.com/download",
        requires_key: false,
        capabilities: &["agent_plan", "local_llm", "zero_cloud_cost"],
    },
    // 3D & Game Asset AI Providers
    ProviderSpec {
        id: "meshy",
        name: "Meshy AI",
        kind: ProviderKind::AssetGen,
        default_model: "meshy-4",
        default_base_url: "https://api.meshy.ai/openapi/v2",
        env_var: Some("MESHY_API_KEY"),
        signin_url: "https://app.meshy.ai/api-keys",
        requires_key: true,
        capabilities: &["text_to_3d", "image_to_3d", "text_to_texture"],
    },
    ProviderSpec {
        id: "tripo",
        name: "Tripo3D",
        kind: ProviderKind::AssetGen,
        default_model: "v2.5-20250123",
        default_base_url: "https://api.tripo3d.ai/v2/openapi",
        env_var: Some("TRIPO_API_KEY"),
        signin_url: "https://platform.tripo3d.ai/api-keys",
        requires_key: true,
        capabilities: &["text_to_3d", "image_to_3d", "auto_rig"],
    },
    ProviderSpec {
        id: "rodin",
        name: "Hyper3D Rodin",
        kind: ProviderKind::AssetGen,
        default_model: "rodin-gen-2",
        default_base_url: "https://hyperhuman.deemos.com/api/v2",
        env_var: Some("RODIN_API_KEY"),
        signin_url: "https://hyper3d.ai",
        requires_key: true,
        capabilities: &["text_to_3d", "image_to_3d"],
    },
    ProviderSpec {
        id: "elevenlabs",
        name: "ElevenLabs Audio/SFX",
        kind: ProviderKind::AssetGen,
        default_model: "eleven_sound_effects_v2",
        default_base_url: "https://api.elevenlabs.io/v1",
        env_var: Some("ELEVENLABS_API_KEY"),
        signin_url: "https://elevenlabs.io/app/settings/api-keys",
        requires_key: true,
        capabilities: &["sfx", "voice"],
    },
    ProviderSpec {
        id: "skybox",
        name: "Blockade Labs Skybox HDRI",
        kind: ProviderKind::AssetGen,
        default_model: "skybox-m3",
        default_base_url: "https://backend.blockadelabs.com/api/v1",
        env_var: Some("SKYBOX_API_KEY"),
        signin_url: "https://skybox.blockadelabs.com",
        requires_key: true,
        capabilities: &["hdri_skybox"],
    },
    ProviderSpec {
        id: "forge3d_local",
        name: "Local Forge3D / TRELLIS.2",
        kind: ProviderKind::AssetGen,
        default_model: "trellis-2-local",
        default_base_url: DEFAULT_FORGE3D_DIR,
        env_var: Some("FORGE3D_HOME"),
        signin_url: "https://github.com/microsoft/TRELLIS",
        requires_key: false,
        capabilities: &["text_to_3d", "image_to_3d", "zero_cloud_cost"],
    },
];

pub fn find_provider(id: &str) -> Option<&'static ProviderSpec> {
    let needle = id.trim().to_ascii_lowercase();
    PROVIDER_CATALOG.iter().find(|p| p.id == needle)
}

/// Mask an API key for safe display in JSON and logs (e.g., `msy_••••1234`).
pub fn mask_key(k: &str) -> String {
    let trimmed = k.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 6 {
        return "••••".to_string();
    }
    if chars.len() <= 10 {
        let head: String = chars[..2].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        return format!("{head}••••{tail}");
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••{tail}")
}

#[derive(Debug, Clone)]
struct StoredAccount {
    api_key: String,
    endpoint: Option<String>,
    model: Option<String>,
    verified: bool,
    credit_balance: Option<Value>,
    note: Option<String>,
    updated_at_unix: u64,
}

impl StoredAccount {
    fn to_vault_json(&self) -> Value {
        json!({
            "api_key": self.api_key,
            "endpoint": self.endpoint,
            "model": self.model,
            "verified": self.verified,
            "credit_balance": self.credit_balance,
            "note": self.note,
            "updated_at_unix": self.updated_at_unix,
        })
    }

    fn from_vault_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let api_key = obj
            .get("api_key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Some(Self {
            api_key,
            endpoint: obj
                .get("endpoint")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            model: obj
                .get("model")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            verified: obj
                .get("verified")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            credit_balance: obj
                .get("credit_balance")
                .filter(|v| !v.is_null())
                .cloned(),
            note: obj
                .get("note")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            updated_at_unix: obj
                .get("updated_at_unix")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        })
    }
}

/// Unified local credential vault, asset generation bridge, and agent planner.
#[derive(Debug, Clone)]
pub struct AiHub {
    vault_path: PathBuf,
    accounts: BTreeMap<String, StoredAccount>,
    allow_network: bool,
}

impl AiHub {
    /// Construct an `AiHub` using the standard OS app-data path.
    pub fn new() -> Self {
        Self::new_with_path(default_ai_accounts_path())
    }

    /// Construct an `AiHub` backed by a specific JSON vault file path.
    pub fn new_with_path(path: PathBuf) -> Self {
        let mut hub = Self {
            vault_path: path,
            accounts: BTreeMap::new(),
            allow_network: true,
        };
        hub.load_vault();
        hub
    }

    /// Construct an offline-only `AiHub` (never executes external `curl` calls — ideal for tests).
    pub fn new_offline(path: PathBuf) -> Self {
        let mut hub = Self::new_with_path(path);
        hub.allow_network = false;
        hub
    }

    pub fn vault_path(&self) -> &Path {
        &self.vault_path
    }

    /// Sign in / save credentials for a provider and run a quick non-destructive live probe.
    pub fn sign_in(
        &mut self,
        provider: &str,
        api_key: &str,
        endpoint: Option<&str>,
        model: Option<&str>,
    ) -> Result<Value, String> {
        let spec = find_provider(provider)
            .ok_or_else(|| format!("unknown AI provider '{provider}'"))?;
        let clean_key = api_key.trim().to_string();
        if spec.requires_key && clean_key.is_empty() {
            return Err(format!(
                "{} requires a non-empty API key (get one at {})",
                spec.name, spec.signin_url
            ));
        }

        let clean_endpoint = endpoint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string());
        let clean_model = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let effective_endpoint = clean_endpoint
            .as_deref()
            .unwrap_or(spec.default_base_url)
            .to_string();

        let (verified, credit_balance, note) = if self.allow_network {
            self.probe_provider(spec, &clean_key, &effective_endpoint)
        } else {
            (
                false,
                None,
                Some("Saved locally (offline mode; live probe skipped)".to_string()),
            )
        };

        let account = StoredAccount {
            api_key: clean_key,
            endpoint: clean_endpoint,
            model: clean_model,
            verified,
            credit_balance,
            note,
            updated_at_unix: unix_now(),
        };

        self.accounts.insert(spec.id.to_string(), account);
        self.save_vault()?;
        Ok(json!({
            "ok": true,
            "provider": self.provider_status_json(spec),
        }))
    }

    /// Remove stored credentials for a provider.
    pub fn sign_out(&mut self, provider: &str) -> Result<Value, String> {
        let spec = find_provider(provider)
            .ok_or_else(|| format!("unknown AI provider '{provider}'"))?;
        let removed = self.accounts.remove(spec.id).is_some();
        self.save_vault()?;
        Ok(json!({
            "ok": true,
            "provider": spec.id,
            "removed_from_vault": removed,
            "status": self.provider_status_json(spec),
        }))
    }

    /// List all 11 built-in providers with masked keys, balances, and capabilities.
    pub fn list_accounts_json(&self) -> Value {
        let mut all = Vec::with_capacity(PROVIDER_CATALOG.len());
        let mut coding_agents = Vec::new();
        let mut asset_providers = Vec::new();

        for spec in PROVIDER_CATALOG {
            let entry = self.provider_status_json(spec);
            match spec.kind {
                ProviderKind::CodingAgent => coding_agents.push(entry.clone()),
                ProviderKind::AssetGen => asset_providers.push(entry.clone()),
            }
            all.push(entry);
        }

        let signed_in_count = all
            .iter()
            .filter(|p| p.get("signed_in").and_then(Value::as_bool).unwrap_or(false))
            .count();

        json!({
            "ok": true,
            "vault_path": self.vault_path.to_string_lossy(),
            "total_providers": PROVIDER_CATALOG.len(),
            "signed_in_count": signed_in_count,
            "coding_agents": coding_agents,
            "asset_providers": asset_providers,
            "providers": all,
        })
    }

    /// Re-probe a provider's live balance / auth status and refresh cached metadata.
    pub fn check_balance(&mut self, provider: &str) -> Result<Value, String> {
        let spec = find_provider(provider)
            .ok_or_else(|| format!("unknown AI provider '{provider}'"))?;
        let (key, _source) = self.resolve_key(spec);
        if spec.requires_key && key.is_empty() {
            return Ok(json!({
                "ok": false,
                "needs_signin": true,
                "provider": spec.id,
                "provider_name": spec.name,
                "signin_url": spec.signin_url,
                "message": format!(
                    "Sign in with your {} API key in AI Studio to check your credit balance.",
                    spec.name
                ),
            }));
        }

        let endpoint = self
            .accounts
            .get(spec.id)
            .and_then(|a| a.endpoint.as_deref())
            .unwrap_or(spec.default_base_url)
            .to_string();

        let (verified, credit_balance, note) = if self.allow_network {
            self.probe_provider(spec, &key, &endpoint)
        } else {
            (
                false,
                None,
                Some("Offline mode; live balance check skipped".to_string()),
            )
        };

        if let Some(acct) = self.accounts.get_mut(spec.id) {
            acct.verified = verified;
            acct.credit_balance = credit_balance.clone();
            acct.note = note.clone();
            acct.updated_at_unix = unix_now();
            let _ = self.save_vault();
        }

        Ok(json!({
            "ok": verified,
            "provider": spec.id,
            "provider_name": spec.name,
            "verified": verified,
            "credit_balance": credit_balance,
            "note": note,
            "masked_key": mask_key(&key),
        }))
    }

    /// Submit a 3D / audio / skybox asset generation request using the user's own provider credits,
    /// or return a zero-credit local procedural / Forge3D asset specification.
    pub fn generate_asset(
        &self,
        provider: &str,
        prompt: &str,
        mode: &str,
        image_url: Option<&str>,
    ) -> Result<Value, String> {
        let clean_prompt = prompt.trim();
        if clean_prompt.is_empty() {
            return Err("asset generation prompt must not be empty".to_string());
        }
        let clean_mode = if mode.trim().is_empty() {
            "text_to_3d"
        } else {
            mode.trim()
        };
        let provider_lc = provider.trim().to_ascii_lowercase();

        // Zero-credit local procedural / Forge3D path
        if provider_lc == "local_procedural" || provider_lc == "forge3d_local" {
            let forge_dir = detect_forge3d_dir();
            let lower = clean_prompt.to_ascii_lowercase();
            let suggested_tool = if lower.contains("cabin")
                || lower.contains("bunker")
                || lower.contains("campfire")
                || lower.contains("hearth")
                || lower.contains("shelter")
            {
                let kind = if lower.contains("bunker") {
                    "sandbag_bunker"
                } else if lower.contains("campfire") || lower.contains("hearth") {
                    "campfire_hearth"
                } else {
                    "cabin"
                };
                json!({
                    "tool": "native_generate_pbr_building",
                    "args": { "kind": kind, "origin": [0.0, 0.0, 0.0], "upload_gpu": true }
                })
            } else {
                let material = if lower.contains("stone") || lower.contains("rock") {
                    "stone"
                } else if lower.contains("steel") || lower.contains("metal") {
                    "brushed_steel"
                } else if lower.contains("asphalt") || lower.contains("road") {
                    "wet_asphalt"
                } else if lower.contains("concrete") {
                    "concrete"
                } else {
                    "timber"
                };
                json!({
                    "tool": "native_spawn_photoreal_item",
                    "args": { "material": material, "texture_dim": 512, "seed": 42 }
                })
            };

            return Ok(json!({
                "ok": true,
                "provider": provider_lc,
                "mode": clean_mode,
                "prompt": clean_prompt,
                "status": "ready_local",
                "estimated_credits": 0,
                "forge3d_detected": forge_dir.is_some(),
                "forge3d_path": forge_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
                "forge3d_command": forge_dir.as_ref().map(|p| format!(
                    "python \"{}\" --prompt \"{}\"",
                    p.join("generate.py").to_string_lossy(),
                    clean_prompt.replace('"', "'")
                )),
                "suggested_tool_call": suggested_tool,
            }));
        }

        let spec = find_provider(&provider_lc)
            .ok_or_else(|| format!("unknown asset provider '{provider}'"))?;
        let (key, _source) = self.resolve_key(spec);
        if spec.requires_key && key.is_empty() {
            return Ok(json!({
                "ok": false,
                "needs_signin": true,
                "provider": spec.id,
                "provider_name": spec.name,
                "signin_url": spec.signin_url,
                "env_var": spec.env_var,
                "message": format!(
                    "Sign in with your {} API key in AI Studio to use your {} credits.",
                    spec.name, spec.name
                ),
            }));
        }

        let base = self
            .accounts
            .get(spec.id)
            .and_then(|a| a.endpoint.as_deref())
            .unwrap_or(spec.default_base_url)
            .trim_end_matches('/');

        if !self.allow_network {
            return Ok(json!({
                "ok": false,
                "offline": true,
                "provider": spec.id,
                "provider_name": spec.name,
                "message": format!("Offline mode enabled; cannot submit live {} job.", spec.name),
            }));
        }

        match spec.id {
            "meshy" => {
                let (endpoint_url, body, est_credits) =
                    if clean_mode == "image_to_3d" && image_url.is_some() {
                        (
                            format!("{base}/image-to-3d"),
                            json!({
                                "image_url": image_url.unwrap_or(""),
                                "enable_pbr": true
                            }),
                            10,
                        )
                    } else {
                        (
                            format!("{base}/text-to-3d"),
                            json!({
                                "mode": "preview",
                                "prompt": clean_prompt,
                                "art_style": "realistic"
                            }),
                            5,
                        )
                    };
                let headers = vec![("Authorization", format!("Bearer {key}"))];
                let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                let task_id = resp
                    .get("result")
                    .and_then(Value::as_str)
                    .or_else(|| resp.get("id").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                let poll_url = if task_id.is_empty() {
                    endpoint_url.clone()
                } else {
                    format!("{endpoint_url}/{task_id}")
                };
                Ok(json!({
                    "ok": true,
                    "provider": "meshy",
                    "mode": clean_mode,
                    "task_id": task_id,
                    "status": "PENDING",
                    "poll_url": poll_url,
                    "estimated_credits": est_credits,
                    "response": resp,
                }))
            }
            "tripo" => {
                let endpoint_url = format!("{base}/task");
                let body = if clean_mode == "image_to_3d" && image_url.is_some() {
                    json!({
                        "type": "image_to_model",
                        "file": { "type": "url", "url": image_url.unwrap_or("") }
                    })
                } else {
                    json!({
                        "type": "text_to_model",
                        "prompt": clean_prompt
                    })
                };
                let headers = vec![("Authorization", format!("Bearer {key}"))];
                let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                let task_id = resp
                    .pointer("/data/task_id")
                    .and_then(Value::as_str)
                    .or_else(|| resp.get("task_id").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                let poll_url = if task_id.is_empty() {
                    endpoint_url
                } else {
                    format!("{base}/task/{task_id}")
                };
                Ok(json!({
                    "ok": true,
                    "provider": "tripo",
                    "mode": clean_mode,
                    "task_id": task_id,
                    "status": "queued",
                    "poll_url": poll_url,
                    "estimated_credits": 10,
                    "response": resp,
                }))
            }
            "rodin" => {
                let endpoint_url = format!("{base}/rodin");
                let body = json!({
                    "prompt": clean_prompt,
                    "tier": "Regular"
                });
                let headers = vec![("Authorization", format!("Bearer {key}"))];
                let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                let task_id = resp
                    .get("uuid")
                    .and_then(Value::as_str)
                    .or_else(|| resp.get("task_id").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                Ok(json!({
                    "ok": true,
                    "provider": "rodin",
                    "mode": clean_mode,
                    "task_id": task_id,
                    "status": "submitted",
                    "poll_url": format!("{base}/status"),
                    "estimated_credits": 5,
                    "response": resp,
                }))
            }
            "elevenlabs" => {
                let endpoint_url = format!("{base}/sound-generation");
                let body = json!({
                    "text": clean_prompt,
                    "duration_seconds": 3.0
                });
                let headers = vec![("xi-api-key", key)];
                let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                Ok(json!({
                    "ok": true,
                    "provider": "elevenlabs",
                    "mode": "sfx",
                    "status": "completed",
                    "response": resp,
                }))
            }
            "skybox" => {
                let endpoint_url = format!("{base}/skybox");
                let body = json!({
                    "prompt": clean_prompt,
                    "skybox_style_id": 2
                });
                let headers = vec![("x-api-key", key)];
                let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                let task_id = resp
                    .get("id")
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                Ok(json!({
                    "ok": true,
                    "provider": "skybox",
                    "mode": "hdri_skybox",
                    "task_id": task_id,
                    "status": "pending",
                    "poll_url": format!("{base}/imagine/requests/{task_id}"),
                    "response": resp,
                }))
            }
            other => Err(format!(
                "provider '{other}' is a coding agent, not a 3D/audio asset generator"
            )),
        }
    }

    /// Plan an in-editor AI agent turn into `{ reply, tool_calls }`.
    ///
    /// Uses live cloud/local LLMs when signed in and online (`openai_codex`, `anthropic_claude`,
    /// `google_gemini`, `local_ollama`), or falls back seamlessly to the deterministic Aether
    /// MCP tool planner so prompts always work even offline or with zero API keys.
    pub fn plan_agent_turn(
        &self,
        provider: &str,
        user_prompt: &str,
        engine_introspect: &Value,
    ) -> Value {
        let provider_lc = provider.trim().to_ascii_lowercase();
        if self.allow_network
            && matches!(
                provider_lc.as_str(),
                "openai_codex" | "anthropic_claude" | "google_gemini" | "local_ollama"
            )
        {
            if let Some(spec) = find_provider(&provider_lc) {
                let (key, _src) = self.resolve_key(spec);
                let has_creds = !spec.requires_key || !key.is_empty();
                if has_creds {
                    let base = self
                        .accounts
                        .get(spec.id)
                        .and_then(|a| a.endpoint.as_deref())
                        .unwrap_or(spec.default_base_url)
                        .trim_end_matches('/');
                    let model = self
                        .accounts
                        .get(spec.id)
                        .and_then(|a| a.model.as_deref())
                        .unwrap_or(spec.default_model);

                    match self.call_live_agent_llm(
                        spec.id,
                        base,
                        model,
                        &key,
                        user_prompt,
                        engine_introspect,
                    ) {
                        Ok((reply, tool_calls)) => {
                            return json!({
                                "ok": true,
                                "provider": spec.id,
                                "model": model,
                                "mode": "live_llm",
                                "fallback": false,
                                "reply": reply,
                                "tool_calls": tool_calls,
                            });
                        }
                        Err(reason) => {
                            let mut det = plan_deterministic(user_prompt, engine_introspect);
                            if let Some(obj) = det.as_object_mut() {
                                obj.insert("requested_provider".into(), json!(spec.id));
                                obj.insert("fallback".into(), json!(true));
                                obj.insert("fallback_reason".into(), json!(reason));
                            }
                            return det;
                        }
                    }
                }
            }
        }

        let mut det = plan_deterministic(user_prompt, engine_introspect);
        if let Some(obj) = det.as_object_mut() {
            obj.insert(
                "requested_provider".into(),
                json!(if provider_lc.is_empty() {
                    "builtin_planner"
                } else {
                    provider_lc.as_str()
                }),
            );
            obj.insert("fallback".into(), json!(false));
        }
        det
    }

    fn call_live_agent_llm(
        &self,
        provider_id: &str,
        base: &str,
        model: &str,
        api_key: &str,
        user_prompt: &str,
        engine_introspect: &Value,
    ) -> Result<(String, Vec<Value>), String> {
        let compact_state = serde_json::to_string(engine_introspect).unwrap_or_else(|_| "{}".into());
        let state_snippet: String = compact_state.chars().take(1800).collect();
        let system_prompt = format!(
            "You are Aether Studio's embedded AI engine copilot. Translate the user's request into valid Aether MCP tool calls.\n\
             Return ONLY valid JSON of the form {{\"reply\": \"concise summary\", \"tool_calls\": [{{\"tool\": \"<tool_name>\", \"args\": {{...}}}}]}}.\n\
             Live engine state: {state_snippet}"
        );

        let raw_text = match provider_id {
            "openai_codex" | "local_ollama" => {
                let url = format!("{base}/chat/completions");
                let mut headers = Vec::new();
                if !api_key.is_empty() {
                    headers.push(("Authorization", format!("Bearer {api_key}")));
                }
                let body = json!({
                    "model": model,
                    "temperature": 0.2,
                    "messages": [
                        { "role": "system", "content": system_prompt },
                        { "role": "user", "content": user_prompt }
                    ]
                });
                let resp = curl_json("POST", &url, &headers, Some(&body), 25)?;
                resp.pointer("/choices/0/message/content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "LLM response missing choices[0].message.content".to_string())?
                    .to_string()
            }
            "anthropic_claude" => {
                let url = format!("{base}/messages");
                let headers = vec![
                    ("x-api-key", api_key.to_string()),
                    ("anthropic-version", "2023-06-01".to_string()),
                ];
                let body = json!({
                    "model": model,
                    "max_tokens": 1024,
                    "system": system_prompt,
                    "messages": [
                        { "role": "user", "content": user_prompt }
                    ]
                });
                let resp = curl_json("POST", &url, &headers, Some(&body), 25)?;
                resp.pointer("/content/0/text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Claude response missing content[0].text".to_string())?
                    .to_string()
            }
            "google_gemini" => {
                let url = format!("{base}/models/{model}:generateContent");
                let headers = vec![("x-goog-api-key", api_key.to_string())];
                let body = json!({
                    "systemInstruction": { "parts": [{ "text": system_prompt }] },
                    "contents": [{ "role": "user", "parts": [{ "text": user_prompt }] }],
                    "generationConfig": { "temperature": 0.2 }
                });
                let resp = curl_json("POST", &url, &headers, Some(&body), 25)?;
                resp.pointer("/candidates/0/content/parts/0/text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        "Gemini response missing candidates[0].content.parts[0].text".to_string()
                    })?
                    .to_string()
            }
            other => return Err(format!("unsupported live LLM provider '{other}'")),
        };

        parse_llm_plan_json(&raw_text)
    }

    fn probe_provider(
        &self,
        spec: &ProviderSpec,
        api_key: &str,
        endpoint: &str,
    ) -> (bool, Option<Value>, Option<String>) {
        let base = endpoint.trim_end_matches('/');
        match spec.id {
            "antigravity" => (
                true,
                None,
                Some("Ready via native stdio MCP (`aether-host --mcp`)".to_string()),
            ),
            "forge3d_local" => {
                if let Some(dir) = detect_forge3d_dir() {
                    (
                        true,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(format!("Detected Forge3D at {}", dir.to_string_lossy())),
                    )
                } else {
                    (
                        false,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(format!(
                            "Local Forge3D not found at {DEFAULT_FORGE3D_DIR} (set FORGE3D_HOME)"
                        )),
                    )
                }
            }
            "tripo" => {
                let url = format!("{base}/user/balance");
                let headers = vec![("Authorization", format!("Bearer {api_key}"))];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(v) => {
                        let bal = v
                            .pointer("/data/balance")
                            .cloned()
                            .or_else(|| v.get("balance").cloned());
                        (true, bal, Some("Verified via Tripo /user/balance".to_string()))
                    }
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "meshy" => {
                let url = format!("{base}/text-to-3d?page_size=1");
                let headers = vec![("Authorization", format!("Bearer {api_key}"))];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(_) => (true, None, Some("Verified via Meshy API".to_string())),
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "openai_codex" => {
                let url = format!("{base}/models");
                let headers = vec![("Authorization", format!("Bearer {api_key}"))];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(_) => (true, None, Some("Verified via OpenAI /models".to_string())),
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "local_ollama" => {
                let url = format!("{base}/models");
                match curl_json("GET", &url, &[], None, 4) {
                    Ok(v) => {
                        let count = v
                            .get("data")
                            .and_then(Value::as_array)
                            .map(|a| a.len())
                            .unwrap_or(0);
                        (
                            true,
                            Some(json!({ "local_models": count })),
                            Some(format!("Connected to local Ollama ({count} models)")),
                        )
                    }
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Saved endpoint; Ollama not reachable ({err})")),
                    ),
                }
            }
            "anthropic_claude" => {
                let url = format!("{base}/models");
                let headers = vec![
                    ("x-api-key", api_key.to_string()),
                    ("anthropic-version", "2023-06-01".to_string()),
                ];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(_) => (true, None, Some("Verified via Anthropic /models".to_string())),
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "google_gemini" => {
                let url = format!("{base}/models");
                let headers = vec![("x-goog-api-key", api_key.to_string())];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(_) => (true, None, Some("Verified via Gemini /models".to_string())),
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "elevenlabs" => {
                let url = format!("{base}/user/subscription");
                let headers = vec![("xi-api-key", api_key.to_string())];
                match curl_json("GET", &url, &headers, None, 6) {
                    Ok(v) => {
                        let used = v.get("character_count").and_then(Value::as_u64).unwrap_or(0);
                        let limit = v.get("character_limit").and_then(Value::as_u64).unwrap_or(0);
                        (
                            true,
                            Some(json!({ "remaining_characters": limit.saturating_sub(used), "character_limit": limit })),
                            Some("Verified via ElevenLabs /user/subscription".to_string()),
                        )
                    }
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            _ => (
                false,
                None,
                Some("Key saved locally (will verify on first job)".to_string()),
            ),
        }
    }

    fn resolve_key(&self, spec: &ProviderSpec) -> (String, &'static str) {
        if let Some(acct) = self.accounts.get(spec.id) {
            if !acct.api_key.is_empty() {
                return (acct.api_key.clone(), "vault");
            }
        }
        if let Some(env_name) = spec.env_var {
            if let Ok(v) = std::env::var(env_name) {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return (trimmed.to_string(), "env");
                }
            }
        }
        (String::new(), "none")
    }

    fn provider_status_json(&self, spec: &ProviderSpec) -> Value {
        let acct = self.accounts.get(spec.id);
        let (resolved_key, key_source) = self.resolve_key(spec);
        let forge_dir = if spec.id == "forge3d_local" {
            detect_forge3d_dir()
        } else {
            None
        };

        let signed_in = match spec.id {
            "antigravity" => true,
            "forge3d_local" => forge_dir.is_some() || acct.is_some(),
            "local_ollama" => acct.is_some(),
            _ => !resolved_key.is_empty(),
        };

        let source = match spec.id {
            "antigravity" => "native_mcp",
            "forge3d_local" if forge_dir.is_some() => "local_detected",
            "local_ollama" if acct.is_some() => "vault",
            _ => key_source,
        };

        let model = acct
            .and_then(|a| a.model.as_deref())
            .unwrap_or(spec.default_model);
        let endpoint = acct
            .and_then(|a| a.endpoint.as_deref())
            .unwrap_or(spec.default_base_url);
        let verified = match spec.id {
            "antigravity" => true,
            "forge3d_local" => forge_dir.is_some(),
            _ => acct.map(|a| a.verified).unwrap_or(false),
        };
        let credit_balance = acct.and_then(|a| a.credit_balance.clone()).or_else(|| {
            if spec.id == "forge3d_local" || spec.id == "local_ollama" {
                Some(json!("0 cloud credits (local)"))
            } else {
                None
            }
        });
        let note = acct.and_then(|a| a.note.clone()).or_else(|| {
            if spec.id == "antigravity" {
                Some("Always ready via `aether-host --mcp`".to_string())
            } else if spec.id == "forge3d_local" {
                forge_dir
                    .as_ref()
                    .map(|p| format!("Detected at {}", p.to_string_lossy()))
            } else {
                None
            }
        });

        let mut obj = Map::new();
        obj.insert("id".into(), json!(spec.id));
        obj.insert("name".into(), json!(spec.name));
        obj.insert("kind".into(), json!(spec.kind.as_str()));
        obj.insert("signed_in".into(), json!(signed_in));
        obj.insert("source".into(), json!(source));
        obj.insert("masked_key".into(), json!(mask_key(&resolved_key)));
        obj.insert("requires_key".into(), json!(spec.requires_key));
        obj.insert("model".into(), json!(model));
        obj.insert("endpoint".into(), json!(endpoint));
        obj.insert("verified".into(), json!(verified));
        obj.insert("credit_balance".into(), credit_balance.unwrap_or(Value::Null));
        obj.insert("capabilities".into(), json!(spec.capabilities));
        obj.insert("signin_url".into(), json!(spec.signin_url));
        obj.insert("env_var".into(), json!(spec.env_var));
        obj.insert("note".into(), json!(note));
        if spec.id == "antigravity" {
            obj.insert(
                "mcp_snippet".into(),
                json!({
                    "mcpServers": {
                        "aether-engine": {
                            "command": "aether-host",
                            "args": ["--mcp"]
                        }
                    }
                }),
            );
        }
        if spec.id == "forge3d_local" {
            obj.insert("detected".into(), json!(forge_dir.is_some()));
        }
        Value::Object(obj)
    }

    fn load_vault(&mut self) {
        let Ok(raw) = fs::read_to_string(&self.vault_path) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        let Some(map) = val.get("accounts").and_then(Value::as_object) else {
            return;
        };
        for (k, v) in map {
            if let Some(acct) = StoredAccount::from_vault_json(v) {
                self.accounts.insert(k.clone(), acct);
            }
        }
    }

    fn save_vault(&self) -> Result<(), String> {
        if let Some(parent) = self.vault_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create AI vault directory: {e}"))?;
        }
        let mut map = Map::new();
        for (k, acct) in &self.accounts {
            map.insert(k.clone(), acct.to_vault_json());
        }
        let doc = json!({
            "version": 1,
            "updated_at_unix": unix_now(),
            "accounts": Value::Object(map),
        });
        let text = serde_json::to_string_pretty(&doc)
            .map_err(|e| format!("failed to serialize AI vault: {e}"))?;
        fs::write(&self.vault_path, text)
            .map_err(|e| format!("failed to write AI vault: {e}"))?;
        Ok(())
    }
}

impl Default for AiHub {
    fn default() -> Self {
        Self::new()
    }
}

/// Zero-extra-crate HTTPS JSON bridge backed by `curl.exe` (Windows) or `curl` (Unix).
pub fn curl_json(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    timeout_s: u32,
) -> Result<Value, String> {
    let bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(bin);
    cmd.arg("--silent")
        .arg("--show-error")
        .arg("--location")
        .arg("--max-time")
        .arg(timeout_s.max(1).to_string())
        .arg("-X")
        .arg(method)
        .arg("--write-out")
        .arg(format!("{HTTP_STATUS_MARKER}%{{http_code}}"));

    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }

    let body_bytes = if let Some(b) = body {
        cmd.arg("-H")
            .arg("Content-Type: application/json")
            .arg("--data-binary")
            .arg("@-");
        Some(serde_json::to_vec(b).map_err(|e| format!("JSON encode error: {e}"))?)
    } else {
        None
    };

    cmd.arg(url)
        .stdin(if body_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to invoke {bin}: {e}"))?;

    if let Some(bytes) = body_bytes {
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&bytes)
                .map_err(|e| format!("failed to pipe request body to {bin}: {e}"))?;
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("{bin} wait error: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let brief: String = stderr.chars().take(200).collect();
        return Err(if brief.is_empty() {
            format!("HTTP client exited with status {}", output.status)
        } else {
            format!("HTTP request failed: {brief}")
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let (resp_body, status_code) = match stdout.rsplit_once(HTTP_STATUS_MARKER) {
        Some((body_part, code_part)) => (
            body_part.trim(),
            code_part.trim().parse::<u16>().unwrap_or(0),
        ),
        None => (stdout.trim(), 200),
    };

    if status_code >= 400 || status_code == 0 {
        let preview: String = resp_body.chars().take(200).collect();
        return Err(format!("HTTP {status_code}: {preview}"));
    }

    if resp_body.is_empty() {
        return Ok(json!({ "ok": true, "status": status_code }));
    }

    match serde_json::from_str::<Value>(resp_body) {
        Ok(v) => Ok(v),
        Err(_) => Ok(json!({ "ok": true, "status": status_code, "raw": resp_body })),
    }
}

/// Deterministic offline-capable Aether Agent Planner translating natural-language intents
/// into valid Aether MCP tool calls.
pub fn plan_deterministic(user_prompt: &str, _engine_introspect: &Value) -> Value {
    let prompt = user_prompt.trim();
    let lower = prompt.to_ascii_lowercase();
    let mut tool_calls: Vec<Value> = Vec::new();
    let mut actions: Vec<&str> = Vec::new();

    // 1. Animation / Biped / Shooter / IK intent
    if contains_any(
        &lower,
        &[
            "biped",
            "animation",
            "sprint",
            "walk",
            "run",
            "character",
            "shooter",
            "ik",
            "recoil",
            "fire weapon",
        ],
    ) {
        let speed = if lower.contains("sprint") || lower.contains("run") {
            6.5
        } else if lower.contains("walk") {
            2.2
        } else {
            4.0
        };
        tool_calls.push(json!({
            "tool": "native_character_ai",
            "args": {
                "dt": 0.016,
                "speed": speed,
                "desired_move": [0.0, 0.0, 1.0]
            }
        }));
        if lower.contains("shooter") || lower.contains("weapon") || lower.contains("fire") {
            tool_calls.push(json!({
                "tool": "native_shooter_step",
                "args": {
                    "dt_s": 0.016,
                    "steps": 4,
                    "ads": lower.contains("ads") || lower.contains("aim")
                }
            }));
        }
        if lower.contains("ik") || lower.contains("biped") {
            tool_calls.push(json!({
                "tool": "native_solve_ik_and_motion",
                "args": {
                    "root": [0.0, 1.0, 0.0],
                    "target": [0.15, 0.0, 0.45],
                    "pole": [0.0, 0.5, 0.6],
                    "upper_len": 0.52,
                    "lower_len": 0.50
                }
            }));
        }
        actions.push("configured biped character animation & locomotion");
    }

    // 2. Path Tracer / Ray Tracing / Golden Hour / God-Rays / Lighting quality
    if contains_any(
        &lower,
        &[
            "path trac",
            "pathtrac",
            "4-bounce",
            "bounce",
            "ray trac",
            "rt gi",
            "golden hour",
            "god-ray",
            "godray",
            "god ray",
            "ultra cinema",
            "aces",
            "bloom",
        ],
    ) {
        let samples = if lower.contains("4-bounce") || lower.contains("4 bounce") || lower.contains("ultra") {
            4
        } else {
            2
        };
        tool_calls.push(json!({
            "tool": "native_render_config",
            "args": {
                "taa": true,
                "rt_gi": true,
                "skylight_samples": samples,
                "reflection_samples": samples,
                "tone_map": "aces",
                "exposure": 1.15
            }
        }));
        tool_calls.push(json!({
            "tool": "native_set_atmosphere",
            "args": {
                "fog_density": 0.018,
                "fog_height_falloff": 0.14,
                "fog_color": if lower.contains("golden") { [0.96, 0.72, 0.46] } else { [0.68, 0.78, 0.90] },
                "bloom_intensity": 0.45,
                "godray_strength": if lower.contains("god") || lower.contains("golden") { 0.85 } else { 0.45 }
            }
        }));
        if lower.contains("golden") || lower.contains("sunset") {
            tool_calls.push(json!({
                "tool": "native_set_weather",
                "args": {
                    "preset": "Clear",
                    "hour": 17.5,
                    "transition_seconds": 1.5
                }
            }));
        }
        actions.push("enabled RT/path-traced GI and atmospheric god-rays");
    }

    // 3. Stormy / Weather / World / Courtyard / Medieval / Game Builder
    if contains_any(
        &lower,
        &[
            "storm",
            "thunder",
            "rain",
            "snow",
            "blizzard",
            "courtyard",
            "medieval",
            "castle",
            "dungeon",
            "forest",
            "build a",
            "create a world",
        ],
    ) {
        let weather = if lower.contains("storm") || lower.contains("thunder") {
            "Thunderstorm"
        } else if lower.contains("rain") {
            "Rain"
        } else if lower.contains("blizzard") {
            "Blizzard"
        } else if lower.contains("snow") {
            "Snow"
        } else {
            "Clear"
        };
        let biome = if lower.contains("medieval") || lower.contains("courtyard") || lower.contains("castle") {
            "medieval_courtyard"
        } else if lower.contains("forest") {
            "alpine_forest"
        } else if lower.contains("desert") {
            "arid_canyon"
        } else {
            "highland_valley"
        };
        let hour = if lower.contains("night") || lower.contains("storm") {
            21.0
        } else if lower.contains("dawn") {
            6.5
        } else {
            15.0
        };
        tool_calls.push(json!({
            "tool": "native_agent_build_game",
            "args": {
                "prompt": prompt,
                "genre": "action_adventure",
                "biome": biome,
                "weather": weather,
                "time_of_day": hour,
                "foliage_count": 240,
                "particle_count": 1024,
                "light_count": 6
            }
        }));
        tool_calls.push(json!({
            "tool": "native_set_weather",
            "args": {
                "preset": weather,
                "hour": hour,
                "transition_seconds": 2.0,
                "step_dt": 0.016
            }
        }));
        actions.push("generated playable environment and dynamic weather");
    }

    // 4. PBR Architecture: Cabin / Campfire / Sandbag Bunker
    if contains_any(
        &lower,
        &["cabin", "campfire", "hearth", "bunker", "sandbag", "shelter"],
    ) {
        if lower.contains("cabin") || lower.contains("shelter") {
            tool_calls.push(json!({
                "tool": "native_generate_pbr_building",
                "args": {
                    "kind": "cabin",
                    "origin": [0.0, 0.0, 0.0],
                    "width": 6.0,
                    "depth": 5.0,
                    "height": 3.4,
                    "texture_dim": 512,
                    "upload_gpu": true
                }
            }));
        }
        if lower.contains("bunker") || lower.contains("sandbag") {
            tool_calls.push(json!({
                "tool": "native_generate_pbr_building",
                "args": {
                    "kind": "sandbag_bunker",
                    "origin": [-6.0, 0.0, 2.0],
                    "texture_dim": 512,
                    "upload_gpu": true
                }
            }));
        }
        if lower.contains("campfire") || lower.contains("hearth") {
            tool_calls.push(json!({
                "tool": "native_generate_pbr_building",
                "args": {
                    "kind": "campfire_hearth",
                    "origin": [4.5, 0.0, 2.5],
                    "texture_dim": 512,
                    "upload_gpu": true
                }
            }));
            tool_calls.push(json!({
                "tool": "native_spawn_particles",
                "args": {
                    "origin": [4.5, 0.55, 2.5],
                    "count": 256,
                    "step_dt": 0.016
                }
            }));
            tool_calls.push(json!({
                "tool": "native_set_point_lights",
                "args": {
                    "add": {
                        "position": [4.5, 1.1, 2.5],
                        "color": [1.0, 0.52, 0.18],
                        "intensity": 18.0,
                        "radius": 12.0,
                        "cast_shadows": true
                    }
                }
            }));
        }
        actions.push("synthesized photoreal PBR architecture & campfire VFX");
    }

    // 5. Game Engine Porting (Unity / Unreal / Godot / Bevy)
    if contains_any(
        &lower,
        &["port", "unity", "unreal", "godot", "bevy", "migrate", ".unity", ".tscn", ".t3d"],
    ) {
        let engine = if lower.contains("unity") || lower.contains(".unity") {
            "unity"
        } else if lower.contains("unreal") || lower.contains(".t3d") {
            "unreal"
        } else if lower.contains("godot") || lower.contains(".tscn") {
            "godot"
        } else if lower.contains("bevy") {
            "bevy"
        } else {
            "auto"
        };
        let mut args = Map::new();
        args.insert("engine".into(), json!(engine));
        if let Some(detected_path) = extract_path_token(prompt) {
            args.insert("path".into(), json!(detected_path));
        }
        tool_calls.push(json!({
            "tool": "native_port_game",
            "args": Value::Object(args)
        }));
        tool_calls.push(json!({
            "tool": "native_render_frame",
            "args": { "frames": 2 }
        }));
        actions.push("scheduled cross-engine scene port");
    }

    // 6. Dramatic / Warm Point Lights
    if contains_any(
        &lower,
        &["point light", "warm light", "dramatic", "torch", "lamp", "lantern"],
    ) {
        tool_calls.push(json!({
            "tool": "native_set_point_lights",
            "args": {
                "lights": [
                    { "position": [-4.0, 2.8, 2.0], "color": [1.0, 0.62, 0.28], "intensity": 22.0, "radius": 16.0, "cast_shadows": true },
                    { "position": [4.0, 2.8, -2.0], "color": [1.0, 0.55, 0.22], "intensity": 20.0, "radius": 16.0, "cast_shadows": true },
                    { "position": [0.0, 4.2, 0.0], "color": [0.78, 0.86, 1.0], "intensity": 12.0, "radius": 20.0, "cast_shadows": false }
                ]
            }
        }));
        actions.push("placed dramatic warm RT-shadowed point lights");
    }

    // 7. Sponza / VR / Cook & Package / Live Profiler
    if lower.contains("sponza") {
        tool_calls.push(json!({
            "tool": "native_load_sponza",
            "args": { "with_lights": true }
        }));
        actions.push("loaded Sponza atrium scene");
    }
    if lower.contains("openxr") || lower.contains(" vr") || lower.starts_with("vr ") || lower.contains("headset") {
        tool_calls.push(json!({
            "tool": "native_vr_configure",
            "args": { "preset": "pcvr_ultra", "foveated_rendering": true, "barrel_distortion": true }
        }));
        actions.push("configured OpenXR VR stereo rendering");
    }
    if lower.contains("package") || lower.contains("cook") || lower.contains("export game") {
        tool_calls.push(json!({
            "tool": "native_cook_and_package",
            "args": { "target": "pc_dx12", "texture_dim": 1024 }
        }));
        actions.push("prepared BC7 cook & .apak package");
    }

    // Default fallback so any prompt yields valid Aether MCP calls
    if tool_calls.is_empty() {
        tool_calls.push(json!({
            "tool": "boot_playable",
            "args": { "goal": if prompt.is_empty() { "explore aether arena" } else { prompt } }
        }));
        tool_calls.push(json!({
            "tool": "observe",
            "args": { "compact": true }
        }));
        actions.push("booted playable world and captured compact observation");
    }

    let reply = format!(
        "Planned {} Aether MCP tool call(s): {}.",
        tool_calls.len(),
        actions.join("; ")
    );

    json!({
        "ok": true,
        "provider": "builtin_planner",
        "model": "aether-deterministic-v1",
        "mode": "deterministic_planner",
        "reply": reply,
        "tool_calls": tool_calls,
    })
}

fn parse_llm_plan_json(raw: &str) -> Result<(String, Vec<Value>), String> {
    let trimmed = raw.trim();
    let candidate = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, r)| r)
            .unwrap_or(rest);
        after_lang
            .rsplit_once("```")
            .map(|(body, _)| body.trim())
            .unwrap_or(after_lang.trim())
    } else if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        &trimmed[start..=end]
    } else {
        trimmed
    };

    let parsed: Value = serde_json::from_str(candidate)
        .map_err(|e| format!("LLM returned non-JSON plan: {e}"))?;
    let reply = parsed
        .get("reply")
        .and_then(Value::as_str)
        .unwrap_or("Planned tool calls.")
        .to_string();
    let calls = parsed
        .get("tool_calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok((reply, calls))
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn extract_path_token(prompt: &str) -> Option<String> {
    for raw in prompt.split_whitespace() {
        let tok = raw.trim_matches(|c| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
        if tok.contains('\\')
            || tok.contains('/')
            || tok.ends_with(".unity")
            || tok.ends_with(".tscn")
            || tok.ends_with(".t3d")
            || tok.ends_with(".scn.ron")
        {
            return Some(tok.to_string());
        }
    }
    None
}

fn detect_forge3d_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("FORGE3D_HOME") {
        let p = PathBuf::from(env_dir.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let default_p = PathBuf::from(DEFAULT_FORGE3D_DIR);
    if default_p.exists() {
        return Some(default_p);
    }
    None
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Default local vault path for `ai_accounts.json`.
pub fn default_ai_accounts_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local)
                    .join("AetherEngine")
                    .join("ai_accounts.json");
            }
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg)
                .join("aether-engine")
                .join("ai_accounts.json");
        }
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("aether-engine")
                .join("ai_accounts.json");
        }
    }
    PathBuf::from("ai_accounts.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "aether_ai_vault_{}_{}_{}.json",
            name,
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn mask_key_never_exposes_secret_middle() {
        assert_eq!(mask_key("msy_9876543210abcd1234"), "msy_••••1234");
        assert_eq!(mask_key("sk-proj-secretvalue9999"), "sk-p••••9999");
        assert_eq!(mask_key("short"), "••••");
        assert_eq!(mask_key(""), "");
    }

    #[test]
    fn vault_signin_mask_list_and_signout() {
        let path = temp_vault_path("signin");
        let mut hub = AiHub::new_offline(path.clone());

        let raw_secret = "msy_super_secret_token_7788";
        let signed = hub
            .sign_in("meshy", raw_secret, None, Some("meshy-4"))
            .expect("sign_in must succeed");
        let serialized_resp = signed.to_string();
        assert!(!serialized_resp.contains(raw_secret));
        assert!(serialized_resp.contains("msy_••••7788"));
        assert_eq!(signed["provider"]["signed_in"], true);

        let list = hub.list_accounts_json();
        assert_eq!(list["total_providers"], 11);
        assert!(!list.to_string().contains(raw_secret));
        assert!(list["coding_agents"].as_array().unwrap().len() == 5);
        assert!(list["asset_providers"].as_array().unwrap().len() == 6);

        // Reload vault from disk
        let reloaded = AiHub::new_offline(path.clone());
        let reloaded_list = reloaded.list_accounts_json();
        let meshy = reloaded_list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "meshy")
            .unwrap();
        assert_eq!(meshy["signed_in"], true);
        assert_eq!(meshy["masked_key"], "msy_••••7788");

        // Sign out
        let out = hub.sign_out("meshy").expect("sign_out must succeed");
        assert_eq!(out["removed_from_vault"], true);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn unsigned_cloud_asset_providers_return_graceful_signin_prompt() {
        let path = temp_vault_path("unsigned");
        let hub = AiHub::new_offline(path.clone());

        for provider in ["meshy", "tripo"] {
            // Only assert unsigned path if the test environment has no env key set for this provider
            let spec = find_provider(provider).unwrap();
            if spec
                .env_var
                .and_then(|e| std::env::var(e).ok())
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                continue;
            }
            let res = hub
                .generate_asset(provider, "ornate bronze dragon statue", "text_to_3d", None)
                .expect("unsigned request should return structured JSON, not Err");
            assert_eq!(res["ok"], false);
            assert_eq!(res["needs_signin"], true);
            assert_eq!(res["provider"], provider);
            assert!(res["signin_url"].as_str().unwrap().starts_with("https://"));
        }

        // Local zero-credit procedural path always succeeds
        let local = hub
            .generate_asset("local_procedural", "wooden cabin in forest", "text_to_3d", None)
            .expect("local procedural should succeed");
        assert_eq!(local["ok"], true);
        assert_eq!(local["estimated_credits"], 0);
        assert_eq!(
            local["suggested_tool_call"]["tool"],
            "native_generate_pbr_building"
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn deterministic_planner_handles_five_plus_core_intents() {
        let path = temp_vault_path("planner");
        let hub = AiHub::new_offline(path.clone());
        let introspect = json!({ "entities": 4, "fps": 120 });

        // 1. Biped shooter sprint
        let p1 = hub.plan_agent_turn(
            "builtin_planner",
            "load biped shooter animation and play sprint",
            &introspect,
        );
        let tools1: Vec<&str> = p1["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["tool"].as_str())
            .collect();
        assert!(tools1.contains(&"native_character_ai"));
        assert!(tools1.contains(&"native_shooter_step"));

        // 2. 4-bounce path tracer + golden hour god-rays
        let p2 = hub.plan_agent_turn(
            "antigravity",
            "enable 4-bounce path tracer and golden hour god-rays",
            &introspect,
        );
        let tools2: Vec<&str> = p2["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["tool"].as_str())
            .collect();
        assert!(tools2.contains(&"native_render_config"));
        assert!(tools2.contains(&"native_set_atmosphere"));
        assert!(tools2.contains(&"native_set_weather"));

        // 3. Stormy medieval courtyard
        let p3 = hub.plan_agent_turn(
            "builtin_planner",
            "build a stormy medieval courtyard",
            &introspect,
        );
        let tools3: Vec<&str> = p3["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["tool"].as_str())
            .collect();
        assert!(tools3.contains(&"native_agent_build_game"));
        assert!(tools3.contains(&"native_set_weather"));

        // 4. Wooden cabin and campfire
        let p4 = hub.plan_agent_turn(
            "builtin_planner",
            "spawn a wooden cabin and campfire",
            &introspect,
        );
        let tools4: Vec<&str> = p4["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["tool"].as_str())
            .collect();
        assert!(tools4.contains(&"native_generate_pbr_building"));
        assert!(tools4.contains(&"native_spawn_particles"));
        assert!(tools4.contains(&"native_set_point_lights"));

        // 5. Port Unity project
        let p5 = hub.plan_agent_turn(
            "builtin_planner",
            "port my unity project scenes/Main.unity",
            &introspect,
        );
        let calls5 = p5["tool_calls"].as_array().unwrap();
        assert_eq!(calls5[0]["tool"], "native_port_game");
        assert_eq!(calls5[0]["args"]["engine"], "unity");
        assert_eq!(calls5[0]["args"]["path"], "scenes/Main.unity");

        // 6. Dramatic warm point lights
        let p6 = hub.plan_agent_turn(
            "builtin_planner",
            "add dramatic warm point lights",
            &introspect,
        );
        let tools6: Vec<&str> = p6["tool_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["tool"].as_str())
            .collect();
        assert!(tools6.contains(&"native_set_point_lights"));

        let _ = fs::remove_file(&path);
    }
}
