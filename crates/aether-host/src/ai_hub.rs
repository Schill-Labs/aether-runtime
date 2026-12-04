//! Unified AI Agent & 3D Asset Provider Hub (BYOK — Sign-In & Use User's Own Credits).
//!
//! - Stores provider credentials locally in `%LOCALAPPDATA%/AetherEngine/ai_accounts.json`
//!   (or `~/.config/aether-engine/ai_accounts.json` on Unix), encrypted at rest via
//!   Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`) or a keyed non-Windows fallback.
//! - NEVER writes plaintext API keys to disk and NEVER emits raw API keys in JSON responses,
//!   tool outputs, or error messages.
//! - Uses `std`, `serde_json`, `sha2`, and `curl`/`curl.exe` for zero-extra-crate HTTPS calls.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_FORGE3D_URL: &str = "http://127.0.0.1:8000";
const DEFAULT_COMFYUI_URL: &str = "http://127.0.0.1:8189";
const HTTP_STATUS_MARKER: &str = "\n__AETHER_HTTP_STATUS__:";
const DPAPI_ENTROPY: &[u8] = b"AetherEngine.AiHub.v1";

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);
/// Single-GPU mutual exclusion lock between `forge3d_local` and `comfyui_local` jobs.
static LOCAL_GPU_JOB_LOCK: Mutex<()> = Mutex::new(());

/// Acquire the global single-GPU local inference lock (RTX 5060 Ti 16 GB mutual exclusion).
pub fn acquire_local_gpu_job_lock() -> std::sync::MutexGuard<'static, ()> {
    LOCAL_GPU_JOB_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Reject banned local models/workflows (Ubisoft LaForge Chord & TangoFlux) from prompts, models, and workflows.
pub fn check_banned_local_model(text: &str) -> Result<(), String> {
    let lower = text.to_ascii_lowercase();
    for banned in ["ubisoft-laforge-chord", "comfyui-chord", "tangoflux"] {
        if lower.contains(banned) {
            return Err(format!(
                "banned model/workflow '{banned}' is prohibited in Aether local AI pipelines"
            ));
        }
    }
    if lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == "chord")
    {
        return Err(
            "banned model/workflow 'chord' is prohibited in Aether local AI pipelines".to_string(),
        );
    }
    Ok(())
}

/// High-level provider category inside the AI Studio Hub.
pub const DEFAULT_VLM_PROVIDER: &str = "local_ollama";
pub const DEFAULT_OLLAMA_VLM_MODEL: &str = "qwen2.5vl:7b";
pub const MAX_VLM_IMAGE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_VLM_IMAGE_WIDTH: u32 = 1920;
pub const MAX_VLM_IMAGE_HEIGHT: u32 = 1080;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlmCritiqueRequest {
    pub provider: String,
    pub model: Option<String>,
    pub fallback_provider: Option<String>,
    pub prompt: String,
    pub image_bytes: Vec<u8>,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlmVisualIssue {
    pub kind: String,
    pub severity: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlmCritiqueResult {
    pub ok: bool,
    pub provider_used: String,
    pub model_used: String,
    pub fallback_used: bool,
    pub fallback_reason: Option<String>,
    pub passed: bool,
    pub visual_issues: Vec<VlmVisualIssue>,
    pub summary: String,
    pub raw_response: String,
}

struct VlmProviderOutcome {
    provider_used: String,
    model_used: String,
    passed: bool,
    visual_issues: Vec<VlmVisualIssue>,
    summary: String,
    raw_response: String,
}

#[derive(Debug)]
struct PreparedVlmImage {
    bytes: Vec<u8>,
    mime_type: String,
    width: u32,
    height: u32,
    mean_luma: f32,
    near_black_fraction: f32,
}

fn prepare_vlm_image(req: &VlmCritiqueRequest) -> Result<PreparedVlmImage, String> {
    if req.image_bytes.is_empty() {
        return Err("VLM image payload is empty".to_string());
    }
    if req.image_bytes.len() > MAX_VLM_IMAGE_BYTES {
        return Err(format!(
            "VLM image payload {} bytes exceeds {} byte limit",
            req.image_bytes.len(),
            MAX_VLM_IMAGE_BYTES
        ));
    }
    let is_png = req.image_bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let is_jpeg = req.image_bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    if !is_png && !is_jpeg {
        return Err("VLM image validation failed: expected PNG or JPEG magic bytes".to_string());
    }

    let (orig_w, orig_h, orig_rgba) = if is_png {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&req.image_bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("corrupt PNG header: {e}"))?;
        let (pw, ph) = {
            let info = reader.info();
            (info.width, info.height)
        };
        let _ = crate::asset_import::validate_image_dimensions("VLM PNG", pw, ph, 4)?;
        let out_buf_size = reader.output_buffer_size();
        if out_buf_size > crate::asset_import::MAX_DECODED_IMAGE_BYTES {
            return Err("VLM PNG buffer exceeds cap".to_string());
        }
        let mut buf = vec![0u8; out_buf_size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("corrupt PNG image data: {e}"))?;
        buf.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buf.into_iter().flat_map(|g| [g, g, g, 255]).collect(),
            other => return Err(format!("unsupported PNG color type for VLM: {other:?}")),
        };
        (info.width, info.height, rgba)
    } else {
        crate::jpeg::decode_jpeg_rgba(&req.image_bytes)
            .map_err(|e| format!("corrupt JPEG image data: {e}"))?
    };

    if orig_w == 0 || orig_h == 0 {
        return Err("VLM image has zero width or height".to_string());
    }
    let expected_len = (orig_w as usize)
        .checked_mul(orig_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "VLM image dimensions overflow".to_string())?;
    if orig_rgba.len() != expected_len {
        return Err(format!(
            "VLM decoded RGBA size mismatch: got {}, expected {expected_len}",
            orig_rgba.len()
        ));
    }

    let (final_w, final_h, final_rgba, send_bytes, send_mime) =
        if orig_w > MAX_VLM_IMAGE_WIDTH || orig_h > MAX_VLM_IMAGE_HEIGHT {
            let scale = (MAX_VLM_IMAGE_WIDTH as f64 / orig_w as f64)
                .min(MAX_VLM_IMAGE_HEIGHT as f64 / orig_h as f64);
            let new_w = ((orig_w as f64 * scale).round() as u32).clamp(1, MAX_VLM_IMAGE_WIDTH);
            let new_h = ((orig_h as f64 * scale).round() as u32).clamp(1, MAX_VLM_IMAGE_HEIGHT);
            let img_buf = image::RgbaImage::from_raw(orig_w, orig_h, orig_rgba)
                .ok_or_else(|| "failed to construct RgbaImage buffer for VLM resize".to_string())?;
            let resized = image::imageops::resize(
                &img_buf,
                new_w,
                new_h,
                image::imageops::FilterType::Triangle,
            );
            let resized_raw = resized.into_raw();
            let mut png_out = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut png_out, new_w, new_h);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder
                    .write_header()
                    .map_err(|e| format!("PNG re-encode header error: {e}"))?;
                writer
                    .write_image_data(&resized_raw)
                    .map_err(|e| format!("PNG re-encode data error: {e}"))?;
            }
            (new_w, new_h, resized_raw, png_out, "image/png".to_string())
        } else {
            let mime = if is_png { "image/png" } else { "image/jpeg" }.to_string();
            (orig_w, orig_h, orig_rgba, req.image_bytes.clone(), mime)
        };

    let px_count = (final_w as f64 * final_h as f64).max(1.0);
    let mut luma_sum = 0.0f64;
    let mut near_black = 0u64;
    for px in final_rgba.as_chunks::<4>().0 {
        let luma =
            (0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]))
                / 255.0;
        luma_sum += luma;
        if luma < 0.04 {
            near_black += 1;
        }
    }

    Ok(PreparedVlmImage {
        bytes: send_bytes,
        mime_type: send_mime,
        width: final_w,
        height: final_h,
        mean_luma: (luma_sum / px_count) as f32,
        near_black_fraction: (near_black as f64 / px_count) as f32,
    })
}

fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, b)| b)
            .unwrap_or(rest);
        if let Some(end_idx) = after_lang.rfind("```") {
            return after_lang[..end_idx].trim();
        }
        return after_lang.trim();
    }
    trimmed
}

fn parse_vlm_critique_text(raw_text: &str) -> Result<(bool, Vec<VlmVisualIssue>, String), String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Err("VLM returned empty response text".to_string());
    }
    let candidate = strip_markdown_json_fence(trimmed);
    let json_slice = match (candidate.find('{'), candidate.rfind('}')) {
        (Some(s), Some(e)) if e > s => Some(&candidate[s..=e]),
        _ => None,
    };

    if let Some(slice) = json_slice {
        if let Ok(v) = serde_json::from_str::<Value>(slice) {
            if let Some(obj) = v.as_object() {
                let mut issues = Vec::new();
                if let Some(arr) = obj
                    .get("visual_issues")
                    .or_else(|| obj.get("issues"))
                    .and_then(Value::as_array)
                {
                    for item in arr {
                        if let Some(m) = item.as_object() {
                            let kind = m
                                .get("kind")
                                .or_else(|| m.get("type"))
                                .or_else(|| m.get("code"))
                                .and_then(Value::as_str)
                                .unwrap_or("visual_defect")
                                .to_string();
                            let severity = m
                                .get("severity")
                                .and_then(Value::as_str)
                                .unwrap_or("warning")
                                .to_ascii_lowercase();
                            let description = m
                                .get("description")
                                .or_else(|| m.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("Visual anomaly detected")
                                .to_string();
                            issues.push(VlmVisualIssue {
                                kind,
                                severity,
                                description,
                            });
                        } else if let Some(s) = item.as_str() {
                            issues.push(VlmVisualIssue {
                                kind: "visual_defect".to_string(),
                                severity: "warning".to_string(),
                                description: s.to_string(),
                            });
                        }
                    }
                }
                for (flag_key, kind, desc) in [
                    (
                        "hud_overlap",
                        "hud_overlap",
                        "HUD elements overlap viewport or each other",
                    ),
                    (
                        "dark_or_black_frame",
                        "dark_or_black_frame",
                        "Rendered frame is excessively dark or black",
                    ),
                    (
                        "dark_frame",
                        "dark_or_black_frame",
                        "Rendered frame is excessively dark or black",
                    ),
                    (
                        "broken_textures_or_materials",
                        "broken_textures_or_materials",
                        "Broken, missing, or magenta placeholder textures/materials detected",
                    ),
                    (
                        "broken_textures",
                        "broken_textures_or_materials",
                        "Broken, missing, or magenta placeholder textures/materials detected",
                    ),
                ] {
                    if obj.get(flag_key).and_then(Value::as_bool) == Some(true)
                        && !issues.iter().any(|i| i.kind == kind)
                    {
                        issues.push(VlmVisualIssue {
                            kind: kind.to_string(),
                            severity: "error".to_string(),
                            description: desc.to_string(),
                        });
                    }
                }
                let has_blocking = issues
                    .iter()
                    .any(|i| i.severity == "error" || i.severity == "critical");
                let passed = obj
                    .get("passed")
                    .and_then(Value::as_bool)
                    .unwrap_or(!has_blocking);
                let summary = obj
                    .get("summary")
                    .or_else(|| obj.get("reply"))
                    .or_else(|| obj.get("message"))
                    .or_else(|| obj.get("verdict"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("VLM visual inspection completed")
                    .to_string();
                return Ok((passed, issues, summary));
            }
        }
    }

    // Plain-text prose fallback when VLM did not emit JSON
    let lower = trimmed.to_ascii_lowercase();
    let mut issues = Vec::new();
    if lower.contains("hud overlap") || lower.contains("hud_overlap") {
        issues.push(VlmVisualIssue {
            kind: "hud_overlap".to_string(),
            severity: "warning".to_string(),
            description: trimmed.chars().take(240).collect(),
        });
    }
    if lower.contains("black frame") || lower.contains("completely dark") {
        issues.push(VlmVisualIssue {
            kind: "dark_or_black_frame".to_string(),
            severity: "error".to_string(),
            description: trimmed.chars().take(240).collect(),
        });
    }
    if lower.contains("broken texture") || lower.contains("missing texture") {
        issues.push(VlmVisualIssue {
            kind: "broken_textures_or_materials".to_string(),
            severity: "error".to_string(),
            description: trimmed.chars().take(240).collect(),
        });
    }
    let passed = !issues
        .iter()
        .any(|i| i.severity == "error" || i.severity == "critical");
    let summary: String = trimmed.chars().take(280).collect();
    Ok((passed, issues, summary))
}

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
        default_model: "qwen2.5-coder:14b-instruct-q4_K_M",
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
        default_base_url: DEFAULT_FORGE3D_URL,
        env_var: Some("FORGE3D_HOME"),
        signin_url: "https://github.com/microsoft/TRELLIS",
        requires_key: false,
        capabilities: &["text_to_3d", "image_to_3d", "zero_cloud_cost"],
    },
];

/// Built-in local GPU service catalog kept separate from `PROVIDER_CATALOG` (11 providers)
/// for legacy provider-count compatibility.
pub const LOCAL_SERVICE_CATALOG: &[ProviderSpec] = &[ProviderSpec {
    id: "comfyui_local",
    name: "Local ComfyUI (SDXL / Flux PBR)",
    kind: ProviderKind::AssetGen,
    default_model: "sdxl_tiling_pbr",
    default_base_url: DEFAULT_COMFYUI_URL,
    env_var: Some("COMFYUI_URL"),
    signin_url: "https://github.com/comfyanonymous/ComfyUI",
    requires_key: false,
    capabilities: &[
        "text_to_texture",
        "pbr_texture",
        "2d_concept",
        "zero_cloud_cost",
    ],
}];

pub fn find_provider(id: &str) -> Option<&'static ProviderSpec> {
    let needle = id.trim().to_ascii_lowercase();
    PROVIDER_CATALOG
        .iter()
        .chain(LOCAL_SERVICE_CATALOG.iter())
        .find(|p| p.id == needle)
}

/// Normalize a `local_ollama` endpoint so host-only URLs (`http://127.0.0.1:11434`)
/// receive `/v1`, while custom proxy paths (e.g. `/ollama/v1`) are preserved.
pub fn normalize_local_ollama_base(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    for scheme in ["http://", "https://"] {
        if lower.starts_with(scheme) {
            let rest = &trimmed[scheme.len()..];
            if !rest.is_empty() && !rest.contains('/') {
                return format!("{trimmed}/v1");
            }
            return trimmed.to_string();
        }
    }
    trimmed.to_string()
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

#[cfg(windows)]
fn dpapi_protect(plaintext: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if plaintext.is_empty() {
        return Ok(String::new());
    }
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plaintext.len()).map_err(|_| "API key too long".to_string())?,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `in_blob` and `entropy_blob` point to valid immutable byte slices for the
    // duration of the Win32 DPAPI call, and `out_blob` is freed via `LocalFree` on success.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            &entropy_blob,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return Err(format!(
            "Windows DPAPI CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let bytes = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let encoded = b64_encode(bytes);
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Ok(encoded)
}

#[cfg(windows)]
fn dpapi_unprotect(encoded: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let trimmed = encoded.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let raw = b64_decode(trimmed)?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(raw.len()).map_err(|_| "DPAPI blob too large".to_string())?,
        pbData: raw.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `in_blob` and `entropy_blob` reference valid slices; `out_blob.pbData` is freed with `LocalFree`.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            &entropy_blob,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return Err(format!(
            "Windows DPAPI CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let plain_bytes =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    String::from_utf8(plain_bytes).map_err(|e| format!("DPAPI decrypted non-UTF8 secret: {e}"))
}

fn fallback_vault_key() -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"AetherEngine.AiHub.NonWindowsFallback.v1");
    for var in ["USER", "USERNAME", "HOME", "USERPROFILE", "XDG_CONFIG_HOME"] {
        if let Ok(v) = std::env::var(var) {
            hasher.update(var.as_bytes());
            hasher.update(b"=");
            hasher.update(v.as_bytes());
            hasher.update(b"\n");
        }
    }
    hasher.finalize().into()
}

#[cfg(any(not(windows), test))]
fn fallback_protect(plaintext: &str) -> String {
    if plaintext.is_empty() {
        return String::new();
    }
    let key = fallback_vault_key();
    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut nonce_h = Sha256::new();
    nonce_h.update(nanos.to_le_bytes());
    nonce_h.update(std::process::id().to_le_bytes());
    nonce_h.update(seq.to_le_bytes());
    let nonce_digest: [u8; 32] = nonce_h.finalize().into();
    let nonce = &nonce_digest[..16];

    let pt = plaintext.as_bytes();
    let mut ct = vec![0u8; pt.len()];
    for (chunk_idx, chunk) in pt.chunks(32).enumerate() {
        let mut ks = Sha256::new();
        ks.update(key);
        ks.update(nonce);
        ks.update((chunk_idx as u32).to_le_bytes());
        let block: [u8; 32] = ks.finalize().into();
        for (i, &b) in chunk.iter().enumerate() {
            ct[chunk_idx * 32 + i] = b ^ block[i];
        }
    }

    let mut mac_h = Sha256::new();
    mac_h.update(key);
    mac_h.update(b"mac");
    mac_h.update(nonce);
    mac_h.update(&ct);
    let mac: [u8; 32] = mac_h.finalize().into();

    let mut out = Vec::with_capacity(16 + ct.len() + 16);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ct);
    out.extend_from_slice(&mac[..16]);
    b64_encode(&out)
}

fn fallback_unprotect(encoded: &str) -> Result<String, String> {
    let trimmed = encoded.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let raw = b64_decode(trimmed)?;
    if raw.len() < 32 {
        return Err("encrypted vault blob too short".to_string());
    }
    let key = fallback_vault_key();
    let nonce = &raw[..16];
    let ct = &raw[16..raw.len() - 16];
    let mac_stored = &raw[raw.len() - 16..];

    let mut mac_h = Sha256::new();
    mac_h.update(key);
    mac_h.update(b"mac");
    mac_h.update(nonce);
    mac_h.update(ct);
    let mac_expected: [u8; 32] = mac_h.finalize().into();
    if mac_stored != &mac_expected[..16] {
        return Err("vault secret MAC verification failed".to_string());
    }

    let mut pt = vec![0u8; ct.len()];
    for (chunk_idx, chunk) in ct.chunks(32).enumerate() {
        let mut ks = Sha256::new();
        ks.update(key);
        ks.update(nonce);
        ks.update((chunk_idx as u32).to_le_bytes());
        let block: [u8; 32] = ks.finalize().into();
        for (i, &b) in chunk.iter().enumerate() {
            pt[chunk_idx * 32 + i] = b ^ block[i];
        }
    }
    String::from_utf8(pt).map_err(|e| format!("decrypted non-UTF8 secret: {e}"))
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
    fn to_vault_json(&self) -> Result<Value, String> {
        let mut obj = Map::new();
        #[cfg(windows)]
        {
            let encrypted = dpapi_protect(&self.api_key)?;
            obj.insert("api_key_dpapi".into(), json!(encrypted));
            obj.insert("key_protection".into(), json!("windows_dpapi_v1"));
        }
        #[cfg(not(windows))]
        {
            // Non-Windows fallback: keyed SHA-256 CTR + MAC envelope (never plaintext on disk).
            let encrypted = fallback_protect(&self.api_key);
            obj.insert("api_key_enc".into(), json!(encrypted));
            obj.insert("key_protection".into(), json!("non_windows_fallback_v1"));
        }
        obj.insert("endpoint".into(), json!(self.endpoint));
        obj.insert("model".into(), json!(self.model));
        obj.insert("verified".into(), json!(self.verified));
        obj.insert("credit_balance".into(), json!(self.credit_balance));
        obj.insert("note".into(), json!(self.note));
        obj.insert("updated_at_unix".into(), json!(self.updated_at_unix));
        Ok(Value::Object(obj))
    }

    fn from_vault_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let api_key = if let Some(dpapi) = obj.get("api_key_dpapi").and_then(Value::as_str) {
            #[cfg(windows)]
            {
                dpapi_unprotect(dpapi).unwrap_or_default()
            }
            #[cfg(not(windows))]
            {
                let _ = dpapi;
                String::new()
            }
        } else if let Some(enc) = obj.get("api_key_enc").and_then(Value::as_str) {
            fallback_unprotect(enc).unwrap_or_default()
        } else {
            // Migrate legacy plaintext `"api_key"` in memory (next save upgrades to encrypted at rest).
            obj.get("api_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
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
    cache_dir: PathBuf,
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
        let cache_dir = default_ai_cache_dir_for_vault(&path);
        Self::new_with_paths(path, cache_dir)
    }

    /// Construct an `AiHub` with explicit isolated vault path and generated-asset cache directory.
    pub fn new_with_paths(vault_path: PathBuf, cache_dir: PathBuf) -> Self {
        let mut hub = Self {
            vault_path,
            cache_dir,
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

    /// Construct an offline-only `AiHub` with explicit isolated vault path and cache directory.
    pub fn new_offline_with_paths(vault_path: PathBuf, cache_dir: PathBuf) -> Self {
        let mut hub = Self::new_with_paths(vault_path, cache_dir);
        hub.allow_network = false;
        hub
    }

    pub fn vault_path(&self) -> &Path {
        &self.vault_path
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn set_cache_dir(&mut self, cache_dir: PathBuf) {
        self.cache_dir = cache_dir;
    }

    pub fn allow_network(&self) -> bool {
        self.allow_network
    }

    /// Returns `true` if the on-disk vault file contains a legacy `"api_key"` field or any
    /// stored account's plaintext secret.
    pub fn has_plaintext_keys_on_disk(&self) -> bool {
        let Ok(raw) = fs::read_to_string(&self.vault_path) else {
            return false;
        };
        if raw.contains("\"api_key\"") {
            return true;
        }
        self.accounts
            .values()
            .any(|a| !a.api_key.is_empty() && raw.contains(&a.api_key))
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
            .map(|s| {
                if spec.id == "local_ollama" {
                    normalize_local_ollama_base(s)
                } else {
                    s.trim_end_matches('/').to_string()
                }
            });
        let clean_model = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        if let Some(ref m) = clean_model {
            check_banned_local_model(m)?;
        }

        let effective_endpoint = if let Some(ref ep) = clean_endpoint {
            ep.clone()
        } else if spec.id == "comfyui_local" {
            std::env::var("COMFYUI_URL")
                .ok()
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| spec.default_base_url.to_string())
        } else if spec.id == "forge3d_local" {
            std::env::var("FORGE3D_API_URL")
                .ok()
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| spec.default_base_url.to_string())
        } else {
            spec.default_base_url.to_string()
        };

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

        let local_services: Vec<Value> = LOCAL_SERVICE_CATALOG
            .iter()
            .map(|spec| self.provider_status_json(spec))
            .collect();

        json!({
            "ok": true,
            "vault_path": self.vault_path.to_string_lossy(),
            "total_providers": PROVIDER_CATALOG.len(),
            "signed_in_count": signed_in_count,
            "coding_agents": coding_agents,
            "asset_providers": asset_providers,
            "providers": all,
            "local_services": local_services,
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
        self.generate_asset_with_options(provider, prompt, mode, image_url, None, false)
    }

    /// Submit an asset generation request with optional cache dir override and binary WAV download.
    pub fn generate_asset_with_options(
        &self,
        provider: &str,
        prompt: &str,
        mode: &str,
        image_url: Option<&str>,
        cache_dir_override: Option<&Path>,
        download_wav_binary: bool,
    ) -> Result<Value, String> {
        let clean_prompt = prompt.trim();
        if clean_prompt.is_empty() {
            return Err("asset generation prompt must not be empty".to_string());
        }
        check_banned_local_model(clean_prompt)?;
        let clean_mode = if mode.trim().is_empty() {
            "text_to_3d"
        } else {
            mode.trim()
        };
        check_banned_local_model(clean_mode)?;
        let provider_lc = provider.trim().to_ascii_lowercase();
        if let Some(acct_model) = self
            .accounts
            .get(&provider_lc)
            .and_then(|a| a.model.as_deref())
        {
            check_banned_local_model(acct_model)?;
        }

        if provider_lc == "forge3d_local" {
            if let Some(http_base) = self.resolve_forge3d_http_base() {
                if !self.allow_network {
                    return Ok(json!({
                        "ok": false,
                        "offline": true,
                        "provider": "forge3d_local",
                        "provider_name": "Local Forge3D / TRELLIS.2",
                        "message": "Offline mode enabled; cannot submit live forge3d_local HTTP job.",
                    }));
                }
                return self.run_forge3d_http_job(
                    &http_base,
                    clean_prompt,
                    clean_mode,
                    image_url,
                    cache_dir_override,
                );
            }
        }

        if provider_lc == "comfyui_local" {
            if !self.allow_network {
                return Ok(json!({
                    "ok": false,
                    "offline": true,
                    "provider": "comfyui_local",
                    "provider_name": "Local ComfyUI (SDXL / Flux PBR)",
                    "message": "Offline mode enabled; cannot submit live comfyui_local job.",
                }));
            }
            let base = self.resolve_comfyui_base();
            let model = self
                .accounts
                .get("comfyui_local")
                .and_then(|a| a.model.as_deref())
                .unwrap_or("sdxl_tiling_pbr");
            return self.run_comfyui_http_job(
                &base,
                clean_prompt,
                clean_mode,
                model,
                cache_dir_override,
            );
        }

        // Zero-credit local procedural / Forge3D directory fallback path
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
                if download_wav_binary {
                    let (status_code, bytes) =
                        curl_bytes("POST", &endpoint_url, &headers, Some(&body), 30)?;
                    let cache_root = cache_dir_override.unwrap_or(&self.cache_dir);
                    fs::create_dir_all(cache_root)
                        .map_err(|e| format!("failed to create cache dir: {e}"))?;
                    let slug = sanitize_filename(clean_prompt);
                    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
                    let file_name = format!("elevenlabs_{}_{}_{}.wav", unix_now(), seq, slug);
                    let out_path = cache_root.join(file_name);
                    fs::write(&out_path, &bytes)
                        .map_err(|e| format!("failed to write downloaded WAV: {e}"))?;
                    Ok(json!({
                        "ok": true,
                        "provider": "elevenlabs",
                        "mode": "sfx",
                        "status": "completed",
                        "http_status": status_code,
                        "asset_kind": "wav",
                        "downloaded_path": out_path.to_string_lossy(),
                        "bytes_len": bytes.len(),
                    }))
                } else {
                    let resp = curl_json("POST", &endpoint_url, &headers, Some(&body), 20)?;
                    Ok(json!({
                        "ok": true,
                        "provider": "elevenlabs",
                        "mode": "sfx",
                        "status": "completed",
                        "response": resp,
                    }))
                }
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
                    .map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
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

    /// Poll a submitted cloud asset task until completion (when `wait == true`) and download the
    /// resulting binary asset (`.glb`, `.hdr`) into `cache_dir`.
    #[allow(clippy::too_many_arguments)]
    pub fn poll_and_download_asset(
        &self,
        provider: &str,
        task_id: &str,
        poll_url: Option<&str>,
        cache_dir_override: Option<&Path>,
        wait: bool,
        timeout_s: u32,
    ) -> Result<Value, String> {
        let provider_lc = provider.trim().to_ascii_lowercase();
        if provider_lc == "local_procedural" {
            return Ok(json!({
                "ok": true,
                "provider": provider_lc,
                "task_id": task_id,
                "status": "ready_local",
                "asset_kind": "local_procedural",
            }));
        }
        if provider_lc == "forge3d_local" {
            if let Some(http_base) = self.resolve_forge3d_http_base() {
                if !task_id.trim().is_empty() && task_id != "local_procedural" {
                    if !self.allow_network {
                        return Ok(json!({
                            "ok": false,
                            "offline": true,
                            "provider": "forge3d_local",
                            "message": "Offline mode enabled; cannot poll forge3d_local job.",
                        }));
                    }
                    let _gpu_guard = LOCAL_GPU_JOB_LOCK
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    return self.poll_and_download_forge3d_job(
                        &http_base,
                        task_id,
                        cache_dir_override,
                        wait,
                        timeout_s,
                    );
                }
            }
            return Ok(json!({
                "ok": true,
                "provider": provider_lc,
                "task_id": task_id,
                "status": "ready_local",
                "asset_kind": "local_procedural",
            }));
        }
        if provider_lc == "comfyui_local" {
            if !self.allow_network {
                return Ok(json!({
                    "ok": false,
                    "offline": true,
                    "provider": "comfyui_local",
                    "message": "Offline mode enabled; cannot poll comfyui_local prompt.",
                }));
            }
            let _gpu_guard = LOCAL_GPU_JOB_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let base = self.resolve_comfyui_base();
            return self.poll_and_download_comfyui_prompt(
                &base,
                task_id,
                cache_dir_override,
                wait,
                timeout_s,
            );
        }

        let spec = find_provider(&provider_lc)
            .ok_or_else(|| format!("unknown asset provider '{provider}'"))?;
        let (key, _src) = self.resolve_key(spec);
        if spec.requires_key && key.is_empty() {
            return Ok(json!({
                "ok": false,
                "needs_signin": true,
                "provider": spec.id,
                "signin_url": spec.signin_url,
            }));
        }
        if !self.allow_network {
            return Ok(json!({
                "ok": false,
                "offline": true,
                "provider": spec.id,
                "message": "Offline mode enabled; cannot poll asset job.",
            }));
        }

        let base = self
            .accounts
            .get(spec.id)
            .and_then(|a| a.endpoint.as_deref())
            .unwrap_or(spec.default_base_url)
            .trim_end_matches('/');

        let safe_task = sanitize_filename(task_id);
        let default_poll_url = match spec.id {
            "meshy" => format!("{base}/text-to-3d/{safe_task}"),
            "tripo" => format!("{base}/task/{safe_task}"),
            "rodin" => format!("{base}/status"),
            "skybox" => format!("{base}/imagine/requests/{safe_task}"),
            other => {
                return Err(format!(
                    "provider '{other}' does not support async task polling"
                ))
            }
        };
        let target_poll_url = poll_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_poll_url);
        let target_poll_url = validate_http_url(target_poll_url)?;

        let headers: Vec<(&str, String)> = match spec.id {
            "meshy" | "tripo" | "rodin" => vec![("Authorization", format!("Bearer {key}"))],
            "skybox" => vec![("x-api-key", key.clone())],
            _ => Vec::new(),
        };

        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_s.max(1) as u64);
        let mut attempts: u32 = 0;

        loop {
            attempts += 1;
            let poll_resp = if spec.id == "rodin" {
                let body = json!({
                    "subscription_key": task_id,
                    "uuid": task_id,
                });
                curl_json("POST", target_poll_url, &headers, Some(&body), 15)?
            } else {
                curl_json("GET", target_poll_url, &headers, None, 15)?
            };

            let remote_status = extract_remote_status(spec.id, &poll_resp);
            let status_lc = remote_status.to_ascii_lowercase();

            if matches!(
                status_lc.as_str(),
                "failed" | "error" | "cancelled" | "canceled" | "expired"
            ) {
                return Err(format!(
                    "{} job '{task_id}' failed with status '{remote_status}': {poll_resp}",
                    spec.id
                ));
            }

            let is_complete = matches!(
                status_lc.as_str(),
                "succeeded" | "success" | "done" | "complete" | "completed"
            );

            if is_complete {
                let (download_url, ext, kind) =
                    extract_download_info(spec.id, base, task_id, &poll_resp, &headers);
                let mut downloaded_path: Option<String> = None;
                let mut bytes_len: usize = 0;

                if let Some(url) = download_url.as_deref() {
                    let clean_dl_url = validate_http_url(url)?;
                    let same_origin = clean_dl_url == base
                        || clean_dl_url
                            .strip_prefix(base)
                            .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('?'));
                    let dl_headers: Vec<(&str, String)> = if same_origin {
                        headers.clone()
                    } else {
                        Vec::new()
                    };
                    let (_code, bytes) = curl_bytes("GET", clean_dl_url, &dl_headers, None, 45)?;
                    bytes_len = bytes.len();
                    let cache_root = cache_dir_override.unwrap_or(&self.cache_dir);
                    fs::create_dir_all(cache_root)
                        .map_err(|e| format!("failed to create cache dir: {e}"))?;
                    let file_name = format!(
                        "{}_{}_{}.{}",
                        spec.id,
                        sanitize_filename(task_id),
                        NONCE_COUNTER.fetch_add(1, Ordering::Relaxed),
                        ext
                    );
                    let out_path = cache_root.join(file_name);
                    fs::write(&out_path, &bytes)
                        .map_err(|e| format!("failed to write downloaded asset: {e}"))?;
                    downloaded_path = Some(out_path.to_string_lossy().to_string());
                }

                return Ok(json!({
                    "ok": true,
                    "provider": spec.id,
                    "task_id": task_id,
                    "status": remote_status,
                    "attempts": attempts,
                    "asset_kind": kind.as_str(),
                    "download_url": download_url,
                    "downloaded_path": downloaded_path,
                    "bytes_len": bytes_len,
                    "poll_response": poll_resp,
                }));
            }

            if !wait || std::time::Instant::now() >= deadline {
                return Ok(json!({
                    "ok": true,
                    "provider": spec.id,
                    "task_id": task_id,
                    "status": remote_status,
                    "attempts": attempts,
                    "pending": true,
                    "poll_url": target_poll_url,
                    "poll_response": poll_resp,
                }));
            }

            std::thread::sleep(Duration::from_millis(80));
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
        let msg = ChatMessage::user(user_prompt);
        self.plan_agent_turn_with_history(provider, None, None, &[msg], engine_introspect)
    }

    /// Multi-turn history-aware agent turn planner supporting `openai_codex`, `anthropic_claude`,
    /// `google_gemini`, `local_ollama`, `antigravity`, and `builtin_planner`.
    pub fn plan_agent_turn_with_history(
        &self,
        provider: &str,
        model_override: Option<&str>,
        system_prompt_override: Option<&str>,
        history: &[ChatMessage],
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
                    let raw_base = self
                        .accounts
                        .get(spec.id)
                        .and_then(|a| a.endpoint.as_deref())
                        .unwrap_or(spec.default_base_url);
                    let base_owned = if spec.id == "local_ollama" {
                        normalize_local_ollama_base(raw_base)
                    } else {
                        raw_base.trim_end_matches('/').to_string()
                    };
                    let base = base_owned.as_str();
                    let model = model_override
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.accounts.get(spec.id).and_then(|a| a.model.as_deref()))
                        .unwrap_or(spec.default_model);

                    match self.call_live_agent_llm_messages(
                        spec.id,
                        base,
                        model,
                        &key,
                        system_prompt_override,
                        history,
                        engine_introspect,
                    ) {
                        Ok((reply, tool_calls, done)) => {
                            return json!({
                                "ok": true,
                                "provider": spec.id,
                                "model": model,
                                "mode": "live_llm",
                                "fallback": false,
                                "done": done,
                                "reply": reply,
                                "tool_calls": tool_calls,
                            });
                        }
                        Err(reason) => {
                            let mut det =
                                plan_deterministic_with_history(history, engine_introspect);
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

        let mut det = plan_deterministic_with_history(history, engine_introspect);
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

    #[allow(clippy::too_many_arguments)]
    fn call_live_agent_llm_messages(
        &self,
        provider_id: &str,
        base: &str,
        model: &str,
        api_key: &str,
        system_prompt_override: Option<&str>,
        history: &[ChatMessage],
        engine_introspect: &Value,
    ) -> Result<(String, Vec<Value>, bool), String> {
        let compact_state =
            serde_json::to_string(engine_introspect).unwrap_or_else(|_| "{}".into());
        let state_snippet: String = compact_state.chars().take(1800).collect();
        let custom_prefix = system_prompt_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("{s}\n"))
            .unwrap_or_default();
        let system_prompt = format!(
            "{custom_prefix}You are Aether Studio's embedded AI engine copilot. Translate the user's request into valid Aether MCP tool calls.\n\
             Return ONLY valid JSON of the form {{\"reply\": \"concise summary\", \"tool_calls\": [{{\"tool\": \"<tool_name>\", \"args\": {{...}}}}], \"done\": false}}.\n\
             Live engine state: {state_snippet}"
        );

        let raw_text = match provider_id {
            "openai_codex" | "local_ollama" => {
                let normalized_base = if provider_id == "local_ollama" {
                    normalize_local_ollama_base(base)
                } else {
                    base.trim_end_matches('/').to_string()
                };
                let url = format!("{normalized_base}/chat/completions");
                let mut headers = Vec::new();
                if !api_key.is_empty() {
                    headers.push(("Authorization", format!("Bearer {api_key}")));
                }
                let mut messages = vec![json!({ "role": "system", "content": system_prompt })];
                for m in history {
                    match m.role {
                        ChatRole::System => {
                            messages.push(json!({ "role": "system", "content": m.content }));
                        }
                        ChatRole::User => {
                            messages.push(json!({ "role": "user", "content": m.content }));
                        }
                        ChatRole::Assistant => {
                            messages.push(json!({ "role": "assistant", "content": m.content }));
                        }
                        ChatRole::Tool => {
                            let tname = m.tool_name.as_deref().unwrap_or("tool");
                            messages.push(json!({
                                "role": "user",
                                "content": format!("[Tool Result: {tname}]\n{}", m.content)
                            }));
                        }
                    }
                }
                let body = json!({
                    "model": model,
                    "temperature": 0.2,
                    "messages": messages,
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
                let mut claude_msgs: Vec<Value> = Vec::new();
                for m in history {
                    let (role_str, text) = match m.role {
                        ChatRole::System => ("user", format!("[System Note]\n{}", m.content)),
                        ChatRole::User => ("user", m.content.clone()),
                        ChatRole::Assistant => ("assistant", m.content.clone()),
                        ChatRole::Tool => {
                            let tname = m.tool_name.as_deref().unwrap_or("tool");
                            ("user", format!("[Tool Result: {tname}]\n{}", m.content))
                        }
                    };
                    if let Some(last) = claude_msgs.last_mut() {
                        if last.get("role").and_then(Value::as_str) == Some(role_str) {
                            let prev = last
                                .get("content")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            last["content"] = json!(format!("{prev}\n\n{text}"));
                            continue;
                        }
                    }
                    claude_msgs.push(json!({ "role": role_str, "content": text }));
                }
                if claude_msgs.is_empty() {
                    claude_msgs.push(json!({ "role": "user", "content": "" }));
                }
                let body = json!({
                    "model": model,
                    "max_tokens": 1024,
                    "system": system_prompt,
                    "messages": claude_msgs,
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
                let mut contents: Vec<Value> = Vec::new();
                for m in history {
                    let (role_str, text) = match m.role {
                        ChatRole::System => ("user", format!("[System Note]\n{}", m.content)),
                        ChatRole::User => ("user", m.content.clone()),
                        ChatRole::Assistant => ("model", m.content.clone()),
                        ChatRole::Tool => {
                            let tname = m.tool_name.as_deref().unwrap_or("tool");
                            ("user", format!("[Tool Result: {tname}]\n{}", m.content))
                        }
                    };
                    contents.push(json!({
                        "role": role_str,
                        "parts": [{ "text": text }]
                    }));
                }
                if contents.is_empty() {
                    contents.push(json!({ "role": "user", "parts": [{ "text": "" }] }));
                }
                let body = json!({
                    "systemInstruction": { "parts": [{ "text": system_prompt }] },
                    "contents": contents,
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

    /// Multimodal VLM visual playtest inspection (`P13`), supporting `local_ollama` (`qwen2.5vl:7b`),
    /// `openai_codex`, `anthropic_claude`, and `google_gemini`, with automatic `fallback_provider`
    /// switching on primary HTTP/transport/JSON errors.
    pub fn critique_image_with_vlm(
        &self,
        req: &VlmCritiqueRequest,
    ) -> Result<VlmCritiqueResult, String> {
        check_banned_local_model(&req.prompt)?;
        if let Some(m) = &req.model {
            check_banned_local_model(m)?;
        }
        let prepared = prepare_vlm_image(req)?;

        let primary_id = {
            let p = req.provider.trim().to_ascii_lowercase();
            if p.is_empty() {
                DEFAULT_VLM_PROVIDER.to_string()
            } else {
                p
            }
        };

        match self.invoke_vlm_provider(
            &primary_id,
            req.model.as_deref(),
            &req.prompt,
            &prepared,
        ) {
            Ok(out) => Ok(VlmCritiqueResult {
                ok: true,
                provider_used: out.provider_used,
                model_used: out.model_used,
                fallback_used: false,
                fallback_reason: None,
                passed: out.passed,
                visual_issues: out.visual_issues,
                summary: out.summary,
                raw_response: out.raw_response,
            }),
            Err(primary_err) => {
                if let Some(fb_raw) = &req.fallback_provider {
                    let fb_id = fb_raw.trim().to_ascii_lowercase();
                    if !fb_id.is_empty() && fb_id != primary_id {
                        return match self.invoke_vlm_provider(&fb_id, None, &req.prompt, &prepared)
                        {
                            Ok(out) => Ok(VlmCritiqueResult {
                                ok: true,
                                provider_used: out.provider_used,
                                model_used: out.model_used,
                                fallback_used: true,
                                fallback_reason: Some(primary_err),
                                passed: out.passed,
                                visual_issues: out.visual_issues,
                                summary: out.summary,
                                raw_response: out.raw_response,
                            }),
                            Err(fb_err) => Err(format!(
                                "primary VLM '{primary_id}' failed ({primary_err}); fallback '{fb_id}' failed ({fb_err})"
                            )),
                        };
                    }
                }
                Err(primary_err)
            }
        }
    }

    fn invoke_vlm_provider(
        &self,
        provider_id: &str,
        model_override: Option<&str>,
        prompt: &str,
        prepared: &PreparedVlmImage,
    ) -> Result<VlmProviderOutcome, String> {
        let spec = find_provider(provider_id)
            .ok_or_else(|| format!("unknown VLM provider '{provider_id}'"))?;
        let (api_key, _source) = self.resolve_key(spec);
        if spec.requires_key && api_key.is_empty() {
            return Err(format!(
                "VLM provider '{}' requires sign-in or API key",
                spec.id
            ));
        }

        let acct = self.accounts.get(spec.id);
        let acct_model = acct
            .and_then(|a| a.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let model = if let Some(m) = model_override.map(str::trim).filter(|s| !s.is_empty()) {
            m.to_string()
        } else if spec.id == "local_ollama" {
            match acct_model {
                Some(m) if !m.to_ascii_lowercase().contains("coder") => m.to_string(),
                _ => DEFAULT_OLLAMA_VLM_MODEL.to_string(),
            }
        } else {
            acct_model.unwrap_or(spec.default_model).to_string()
        };
        check_banned_local_model(&model)?;

        let base = acct
            .and_then(|a| a.endpoint.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(spec.default_base_url);

        let system_prompt = "You are Aether Engine's multimodal VLM PlaytestCritic. Inspect the rendered game viewport frame for visual defects (hud_overlap, dark_or_black_frame, broken_textures_or_materials, clipping, unreadable UI). Respond ONLY with JSON: {\"passed\": bool, \"summary\": \"...\", \"visual_issues\": [{\"kind\": \"...\", \"severity\": \"info|warning|error|critical\", \"description\": \"...\"}]}.";
        let user_prompt = format!(
            "{}\n[Frame telemetry: {}x{}, mean_luma={:.3}, near_black_fraction={:.3}]",
            if prompt.trim().is_empty() {
                "Inspect this viewport screenshot for visual defects."
            } else {
                prompt.trim()
            },
            prepared.width,
            prepared.height,
            prepared.mean_luma,
            prepared.near_black_fraction
        );
        let b64 = b64_encode(&prepared.bytes);

        let raw_text = match spec.id {
            "local_ollama" | "openai_codex" => {
                let normalized_base = if spec.id == "local_ollama" {
                    normalize_local_ollama_base(base)
                } else {
                    base.trim_end_matches('/').to_string()
                };
                let url = format!("{normalized_base}/chat/completions");
                let mut headers = Vec::new();
                if !api_key.is_empty() {
                    headers.push(("Authorization", format!("Bearer {api_key}")));
                }
                let data_uri = format!("data:{};base64,{b64}", prepared.mime_type);
                let body = json!({
                    "model": model,
                    "temperature": 0.1,
                    "messages": [
                        { "role": "system", "content": system_prompt },
                        {
                            "role": "user",
                            "content": [
                                { "type": "text", "text": user_prompt },
                                { "type": "image_url", "image_url": { "url": data_uri } }
                            ]
                        }
                    ]
                });
                let resp = curl_json_strict("POST", &url, &headers, Some(&body), 30)?;
                let content = resp
                    .pointer("/choices/0/message/content")
                    .ok_or_else(|| "VLM response missing choices[0].message.content".to_string())?;
                if let Some(s) = content.as_str() {
                    s.to_string()
                } else if let Some(arr) = content.as_array() {
                    arr.iter()
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    return Err("VLM choices[0].message.content has unsupported type".to_string());
                }
            }
            "anthropic_claude" => {
                let url = format!("{}/messages", base.trim_end_matches('/'));
                let headers = vec![
                    ("x-api-key", api_key.clone()),
                    ("anthropic-version", "2023-06-01".to_string()),
                ];
                let body = json!({
                    "model": model,
                    "max_tokens": 1024,
                    "system": system_prompt,
                    "messages": [{
                        "role": "user",
                        "content": [
                            {
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": prepared.mime_type,
                                    "data": b64
                                }
                            },
                            { "type": "text", "text": user_prompt }
                        ]
                    }]
                });
                let resp = curl_json_strict("POST", &url, &headers, Some(&body), 30)?;
                resp.pointer("/content/0/text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "Claude VLM response missing content[0].text".to_string())?
                    .to_string()
            }
            "google_gemini" => {
                let url = format!(
                    "{}/models/{model}:generateContent",
                    base.trim_end_matches('/')
                );
                let headers = vec![("x-goog-api-key", api_key.clone())];
                let body = json!({
                    "systemInstruction": { "parts": [{ "text": system_prompt }] },
                    "contents": [{
                        "role": "user",
                        "parts": [
                            { "inline_data": { "mime_type": prepared.mime_type, "data": b64 } },
                            { "text": user_prompt }
                        ]
                    }],
                    "generationConfig": { "temperature": 0.1 }
                });
                let resp = curl_json_strict("POST", &url, &headers, Some(&body), 30)?;
                resp.pointer("/candidates/0/content/parts/0/text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        "Gemini VLM response missing candidates[0].content.parts[0].text"
                            .to_string()
                    })?
                    .to_string()
            }
            other => {
                return Err(format!(
                    "provider '{other}' does not support multimodal VLM critique"
                ));
            }
        };

        let (passed, visual_issues, summary) = parse_vlm_critique_text(&raw_text)?;
        Ok(VlmProviderOutcome {
            provider_used: spec.id.to_string(),
            model_used: model,
            passed,
            visual_issues,
            summary,
            raw_response: raw_text,
        })
    }

    fn probe_provider(
        &self,
        spec: &ProviderSpec,
        api_key: &str,
        endpoint: &str,
    ) -> (bool, Option<Value>, Option<String>) {
        let base_owned = if spec.id == "local_ollama" {
            normalize_local_ollama_base(endpoint)
        } else {
            endpoint.trim_end_matches('/').to_string()
        };
        let base = base_owned.as_str();
        match spec.id {
            "antigravity" => (
                true,
                None,
                Some("Ready via native stdio MCP (`aether-host --mcp`)".to_string()),
            ),
            "forge3d_local" => {
                let http_url = if endpoint.to_ascii_lowercase().starts_with("http://")
                    || endpoint.to_ascii_lowercase().starts_with("https://")
                {
                    Some(base.to_string())
                } else {
                    std::env::var("FORGE3D_API_URL")
                        .ok()
                        .map(|s| s.trim().trim_end_matches('/').to_string())
                        .filter(|s| {
                            let lc = s.to_ascii_lowercase();
                            lc.starts_with("http://") || lc.starts_with("https://")
                        })
                };
                if let Some(api_base) = http_url {
                    let url = format!("{api_base}/api/health");
                    match curl_json_strict("GET", &url, &[], None, 5) {
                        Ok(v) => {
                            let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
                            (
                                ok,
                                Some(json!({ "credits": "unlimited_local" })),
                                Some(format!("Connected to Forge3D HTTP API at {api_base}")),
                            )
                        }
                        Err(err) => (
                            false,
                            Some(json!({ "credits": "unlimited_local" })),
                            Some(format!("Forge3D HTTP API unavailable at {api_base} ({err})")),
                        ),
                    }
                } else if let Some(dir) = detect_forge3d_dir() {
                    (
                        true,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(format!("Detected Forge3D at {}", dir.to_string_lossy())),
                    )
                } else {
                    (
                        false,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(
                            "Local Forge3D not found (set FORGE3D_HOME or FORGE3D_API_URL)"
                                .to_string(),
                        ),
                    )
                }
            }
            "comfyui_local" => {
                let url = format!("{base}/system_stats");
                match curl_json_strict("GET", &url, &[], None, 5) {
                    Ok(_) => (
                        true,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(format!("Connected to local ComfyUI at {base}")),
                    ),
                    Err(err) => (
                        false,
                        Some(json!({ "credits": "unlimited_local" })),
                        Some(format!("Saved endpoint; ComfyUI not reachable ({err})")),
                    ),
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
            "rodin" => {
                let url = format!("{base}/status");
                let headers = vec![("Authorization", format!("Bearer {api_key}"))];
                let body = json!({});
                match curl_json("POST", &url, &headers, Some(&body), 6) {
                    Ok(v) => {
                        let st = v.get("status").and_then(Value::as_str).unwrap_or("ok");
                        (
                            true,
                            None,
                            Some(format!("Verified via Hyper3D Rodin /status ({st})")),
                        )
                    }
                    Err(err) => (
                        false,
                        None,
                        Some(format!("Key saved; live probe unavailable ({err})")),
                    ),
                }
            }
            "skybox" => {
                let styles_url = format!("{base}/skybox/styles");
                let headers = vec![("x-api-key", api_key.to_string())];
                match curl_json("GET", &styles_url, &headers, None, 6) {
                    Ok(_) => (
                        true,
                        None,
                        Some("Verified via Blockade Labs Skybox /skybox/styles".to_string()),
                    ),
                    Err(err) if err.starts_with("HTTP 404:") => {
                        let fallback_url = format!("{base}/imagine/requests/0");
                        match curl_json("GET", &fallback_url, &headers, None, 6) {
                            Ok(_) => (
                                true,
                                None,
                                Some("Verified via Skybox /imagine/requests/0".to_string()),
                            ),
                            Err(err2) => (
                                false,
                                None,
                                Some(format!("Key saved; live probe unavailable ({err2})")),
                            ),
                        }
                    }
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
        let forge_http = if spec.id == "forge3d_local" {
            self.resolve_forge3d_http_base()
        } else {
            None
        };
        let comfy_env = if spec.id == "comfyui_local" {
            std::env::var("COMFYUI_URL")
                .ok()
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
        } else {
            None
        };

        let signed_in = match spec.id {
            "antigravity" => true,
            "forge3d_local" => forge_dir.is_some() || acct.is_some() || forge_http.is_some(),
            "local_ollama" => acct.is_some(),
            "comfyui_local" => acct.is_some() || comfy_env.is_some(),
            _ => !resolved_key.is_empty(),
        };

        let source = match spec.id {
            "antigravity" => "native_mcp",
            "forge3d_local" if forge_http.is_some() => "http_api",
            "forge3d_local" if forge_dir.is_some() => "local_detected",
            "local_ollama" if acct.is_some() => "vault",
            "comfyui_local" if acct.is_some() => "vault",
            "comfyui_local" if comfy_env.is_some() => "env",
            _ => key_source,
        };

        let model = acct
            .and_then(|a| a.model.as_deref())
            .unwrap_or(spec.default_model);
        let endpoint_owned: String = if spec.id == "comfyui_local" {
            self.resolve_comfyui_base()
        } else if spec.id == "forge3d_local" {
            forge_http
                .clone()
                .or_else(|| acct.and_then(|a| a.endpoint.clone()))
                .unwrap_or_else(|| spec.default_base_url.to_string())
        } else {
            acct.and_then(|a| a.endpoint.as_deref())
                .unwrap_or(spec.default_base_url)
                .to_string()
        };
        let endpoint = endpoint_owned.as_str();
        let verified = match spec.id {
            "antigravity" => true,
            "forge3d_local" => acct.map(|a| a.verified).unwrap_or(false) || forge_dir.is_some(),
            _ => acct.map(|a| a.verified).unwrap_or(false),
        };
        let credit_balance = acct.and_then(|a| a.credit_balance.clone()).or_else(|| {
            if matches!(
                spec.id,
                "forge3d_local" | "local_ollama" | "comfyui_local"
            ) {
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
            map.insert(k.clone(), acct.to_vault_json()?);
        }
        let doc = json!({
            "version": 2,
            "updated_at_unix": unix_now(),
            "accounts": Value::Object(map),
        });
        let text = serde_json::to_string_pretty(&doc)
            .map_err(|e| format!("failed to serialize AI vault: {e}"))?;
        fs::write(&self.vault_path, text)
            .map_err(|e| format!("failed to write AI vault: {e}"))?;
        Ok(())
    }

    fn resolve_forge3d_http_base(&self) -> Option<String> {
        if let Some(ep) = self
            .accounts
            .get("forge3d_local")
            .and_then(|a| a.endpoint.as_deref())
        {
            let clean = ep.trim().trim_end_matches('/');
            let lc = clean.to_ascii_lowercase();
            if lc.starts_with("http://") || lc.starts_with("https://") {
                return Some(clean.to_string());
            }
        }
        if let Ok(env_url) = std::env::var("FORGE3D_API_URL") {
            let clean = env_url.trim().trim_end_matches('/');
            let lc = clean.to_ascii_lowercase();
            if lc.starts_with("http://") || lc.starts_with("https://") {
                return Some(clean.to_string());
            }
        }
        None
    }

    fn resolve_comfyui_base(&self) -> String {
        if let Some(ep) = self
            .accounts
            .get("comfyui_local")
            .and_then(|a| a.endpoint.as_deref())
        {
            let clean = ep.trim().trim_end_matches('/');
            let lc = clean.to_ascii_lowercase();
            if lc.starts_with("http://") || lc.starts_with("https://") {
                return clean.to_string();
            }
        }
        if let Ok(env_url) = std::env::var("COMFYUI_URL") {
            let clean = env_url.trim().trim_end_matches('/');
            let lc = clean.to_ascii_lowercase();
            if lc.starts_with("http://") || lc.starts_with("https://") {
                return clean.to_string();
            }
        }
        DEFAULT_COMFYUI_URL.to_string()
    }

    fn forge3d_headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = Vec::new();
        let vault_key = self
            .accounts
            .get("forge3d_local")
            .map(|a| a.api_key.trim().to_string())
            .filter(|k| !k.is_empty());
        let env_key = std::env::var("FORGE3D_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(k) = vault_key.or(env_key) {
            headers.push(("X-API-Key", k));
        }
        headers
    }

    fn run_forge3d_http_job(
        &self,
        base: &str,
        clean_prompt: &str,
        clean_mode: &str,
        image_url: Option<&str>,
        cache_dir_override: Option<&Path>,
    ) -> Result<Value, String> {
        let _gpu_guard = LOCAL_GPU_JOB_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        // Best-effort VRAM release from ComfyUI if configured (short 1s timeout, non-fatal)
        let comfy_configured = self
            .accounts
            .get("comfyui_local")
            .and_then(|a| a.endpoint.as_deref())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            || std::env::var("COMFYUI_URL")
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        if comfy_configured {
            let comfy_base = self.resolve_comfyui_base();
            let free_url = format!("{comfy_base}/free");
            let free_body = json!({ "unload_models": true, "free_memory": true });
            let _ = curl_json("POST", &free_url, &[], Some(&free_body), 1);
        }

        let image_bytes = image_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|p| fs::read(p).ok())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(build_minimal_png_bytes);
        let asset_name = sanitize_filename(&clean_prompt.chars().take(32).collect::<String>());
        let (boundary, multipart_body) = build_forge3d_multipart_body(
            &image_bytes,
            "game",
            "1.0",
            &asset_name,
        );
        let headers = self.forge3d_headers();
        let submit_url = format!("{base}/api/jobs");
        let resp = curl_multipart_json_strict(
            &submit_url,
            &headers,
            &boundary,
            &multipart_body,
            30,
        )?;
        let task_id = resp
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("forge3d_local /api/jobs response missing 'id': {resp}"))?
            .to_string();

        let mut polled = self.poll_and_download_forge3d_job(
            base,
            &task_id,
            cache_dir_override,
            true,
            45,
        )?;
        if let Some(obj) = polled.as_object_mut() {
            let forge_dir = detect_forge3d_dir();
            obj.insert("mode".into(), json!(clean_mode));
            obj.insert("prompt".into(), json!(clean_prompt));
            obj.insert("estimated_credits".into(), json!(0));
            obj.insert("forge3d_detected".into(), json!(forge_dir.is_some()));
            if let Some(dir) = forge_dir {
                obj.insert("forge3d_path".into(), json!(dir.to_string_lossy().to_string()));
            }
        }
        Ok(polled)
    }

    fn poll_and_download_forge3d_job(
        &self,
        base: &str,
        task_id: &str,
        cache_dir_override: Option<&Path>,
        wait: bool,
        timeout_s: u32,
    ) -> Result<Value, String> {
        let safe_id = sanitize_filename(task_id);
        let poll_url = format!("{base}/api/jobs/{safe_id}");
        let headers = self.forge3d_headers();
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_s.max(1) as u64);
        let mut attempts: u32 = 0;

        loop {
            attempts += 1;
            let job = curl_json_strict("GET", &poll_url, &headers, None, 15)?;
            let status = job
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let status_lc = status.to_ascii_lowercase();

            if matches!(status_lc.as_str(), "failed" | "error" | "cancelled" | "canceled") {
                return Err(format!("forge3d_local job '{task_id}' failed: {job}"));
            }

            if matches!(
                status_lc.as_str(),
                "done" | "succeeded" | "success" | "complete" | "completed"
            ) {
                let files: Vec<String> = job
                    .get("files")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let glb_file = files
                    .iter()
                    .find(|f| f.to_ascii_lowercase().ends_with(".glb"))
                    .cloned()
                    .ok_or_else(|| {
                        format!("forge3d_local job '{task_id}' completed with no .glb file in {files:?}")
                    })?;

                let dl_url = format!("{base}/api/jobs/{safe_id}/files/{glb_file}");
                let (_code, bytes) = curl_bytes("GET", &dl_url, &headers, None, 45)?;
                let cache_root = cache_dir_override.unwrap_or(&self.cache_dir);
                fs::create_dir_all(cache_root)
                    .map_err(|e| format!("failed to create cache dir: {e}"))?;
                let file_name = format!(
                    "forge3d_{}_{}_{}",
                    safe_id,
                    NONCE_COUNTER.fetch_add(1, Ordering::Relaxed),
                    sanitize_filename(&glb_file)
                );
                let out_path = cache_root.join(file_name);
                fs::write(&out_path, &bytes)
                    .map_err(|e| format!("failed to write forge3d .glb: {e}"))?;
                let out_str = out_path.to_string_lossy().to_string();

                return Ok(json!({
                    "ok": true,
                    "provider": "forge3d_local",
                    "task_id": task_id,
                    "status": "done",
                    "attempts": attempts,
                    "estimated_credits": 0,
                    "asset_kind": "glb",
                    "output_path": out_str,
                    "path": out_str,
                    "downloaded_path": out_str,
                    "bytes_len": bytes.len(),
                    "files": files,
                    "poll_url": poll_url,
                    "poll_response": job,
                }));
            }

            if !wait || std::time::Instant::now() >= deadline {
                return Ok(json!({
                    "ok": true,
                    "provider": "forge3d_local",
                    "task_id": task_id,
                    "status": status,
                    "attempts": attempts,
                    "pending": true,
                    "poll_url": poll_url,
                    "poll_response": job,
                }));
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn run_comfyui_http_job(
        &self,
        base: &str,
        clean_prompt: &str,
        clean_mode: &str,
        model: &str,
        cache_dir_override: Option<&Path>,
    ) -> Result<Value, String> {
        let _gpu_guard = LOCAL_GPU_JOB_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        check_banned_local_model(model)?;
        let workflow = build_comfyui_pbr_workflow_json(clean_prompt, clean_mode, model);
        let wf_text = serde_json::to_string(&workflow)
            .map_err(|e| format!("failed to serialize ComfyUI workflow: {e}"))?;
        check_banned_local_model(&wf_text)?;

        let submit_body = json!({
            "prompt": workflow,
            "client_id": "aether_engine",
        });
        let submit_url = format!("{base}/prompt");
        let resp = curl_json_strict("POST", &submit_url, &[], Some(&submit_body), 20)?;

        let prompt_id = resp
            .get("prompt_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("comfyui_local /prompt missing valid 'prompt_id': {resp}"))?
            .to_string();

        let has_node_errors = match resp.get("node_errors") {
            None | Some(Value::Null) => false,
            Some(Value::Object(m)) => !m.is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            Some(Value::String(s)) => !s.trim().is_empty(),
            Some(_) => true,
        };
        if has_node_errors {
            return Err(format!(
                "comfyui_local /prompt returned node_errors: {}",
                resp["node_errors"]
            ));
        }

        let mut polled = self.poll_and_download_comfyui_prompt(
            base,
            &prompt_id,
            cache_dir_override,
            true,
            45,
        )?;
        if let Some(obj) = polled.as_object_mut() {
            obj.insert("mode".into(), json!(clean_mode));
            obj.insert("prompt".into(), json!(clean_prompt));
            obj.insert("prompt_id".into(), json!(prompt_id));
            obj.insert("estimated_credits".into(), json!(0));
        }
        Ok(polled)
    }

    fn poll_and_download_comfyui_prompt(
        &self,
        base: &str,
        prompt_id: &str,
        cache_dir_override: Option<&Path>,
        wait: bool,
        timeout_s: u32,
    ) -> Result<Value, String> {
        let safe_pid = sanitize_filename(prompt_id);
        let history_url = format!("{base}/history/{safe_pid}");
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_s.max(1) as u64);
        let mut attempts: u32 = 0;

        loop {
            attempts += 1;
            let hist = curl_json_strict("GET", &history_url, &[], None, 15)?;
            if let Some(entry) = hist.get(prompt_id).or_else(|| hist.get(&safe_pid)) {
                let status_str = entry
                    .pointer("/status/status_str")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                if status_str.eq_ignore_ascii_case("error")
                    || status_str.eq_ignore_ascii_case("failed")
                {
                    return Err(format!(
                        "comfyui_local prompt '{prompt_id}' failed: {entry}"
                    ));
                }

                let mut images: Vec<(String, String, String)> = Vec::new();
                if let Some(outputs) = entry.get("outputs").and_then(Value::as_object) {
                    for (_node_id, node_out) in outputs {
                        if let Some(arr) = node_out.get("images").and_then(Value::as_array) {
                            for img in arr {
                                if let Some(fname) = img.get("filename").and_then(Value::as_str) {
                                    let sf = img
                                        .get("subfolder")
                                        .and_then(Value::as_str)
                                        .unwrap_or("");
                                    let tp = img
                                        .get("type")
                                        .and_then(Value::as_str)
                                        .unwrap_or("output");
                                    images.push((fname.to_string(), sf.to_string(), tp.to_string()));
                                }
                            }
                        }
                    }
                }

                let completed = entry
                    .pointer("/status/completed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || status_str.eq_ignore_ascii_case("success");

                if !images.is_empty() || completed {
                    if images.is_empty() {
                        return Err(format!(
                            "comfyui_local prompt '{prompt_id}' completed with zero output images"
                        ));
                    }
                    let cache_root = cache_dir_override.unwrap_or(&self.cache_dir);
                    fs::create_dir_all(cache_root)
                        .map_err(|e| format!("failed to create cache dir: {e}"))?;
                    let mut downloaded_files = Vec::new();
                    let mut total_bytes = 0usize;

                    for (fname, subfolder, img_type) in &images {
                        let view_url = format!(
                            "{base}/view?filename={}&subfolder={}&type={}",
                            url_encode_component(fname),
                            url_encode_component(subfolder),
                            url_encode_component(img_type),
                        );
                        let (_code, bytes) = curl_bytes("GET", &view_url, &[], None, 30)?;
                        total_bytes += bytes.len();
                        let out_name = format!(
                            "comfyui_{}_{}_{}",
                            safe_pid,
                            NONCE_COUNTER.fetch_add(1, Ordering::Relaxed),
                            sanitize_filename(fname),
                        );
                        let out_path = cache_root.join(out_name);
                        fs::write(&out_path, &bytes)
                            .map_err(|e| format!("failed to write ComfyUI output image: {e}"))?;
                        downloaded_files.push(out_path.to_string_lossy().to_string());
                    }

                    let first = downloaded_files[0].clone();
                    return Ok(json!({
                        "ok": true,
                        "provider": "comfyui_local",
                        "prompt_id": prompt_id,
                        "task_id": prompt_id,
                        "status": "done",
                        "attempts": attempts,
                        "estimated_credits": 0,
                        "asset_kind": "png",
                        "output_path": first,
                        "path": first,
                        "downloaded_path": first,
                        "bytes_len": total_bytes,
                        "files": downloaded_files,
                        "poll_url": history_url,
                    }));
                }
            }

            if !wait || std::time::Instant::now() >= deadline {
                return Ok(json!({
                    "ok": true,
                    "provider": "comfyui_local",
                    "prompt_id": prompt_id,
                    "task_id": prompt_id,
                    "status": "pending",
                    "attempts": attempts,
                    "pending": true,
                    "poll_url": history_url,
                }));
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

impl Default for AiHub {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_http_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL must not be empty".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(format!(
            "unsupported URL scheme (only http:// and https:// are allowed): '{trimmed}'"
        ));
    }
    if trimmed
        .bytes()
        .any(|b| b <= 0x1F || b == 0x7F || b.is_ascii_whitespace())
    {
        return Err("URL contains invalid control or whitespace characters".to_string());
    }
    Ok(trimmed)
}

/// Binary-safe HTTP/HTTPS client backed by `curl.exe` (Windows) or `curl` (Unix).
pub fn curl_bytes(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    timeout_s: u32,
) -> Result<(u16, Vec<u8>), String> {
    let clean_url = validate_http_url(url)?;
    let bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(bin);
    cmd.arg("--silent")
        .arg("--show-error")
        .arg("--location")
        .arg("--proto")
        .arg("=http,https")
        .arg("--proto-redir")
        .arg("=http,https")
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

    cmd.arg("--")
        .arg(clean_url)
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

    let stdout = &output.stdout;
    let marker = HTTP_STATUS_MARKER.as_bytes();
    let (resp_bytes, status_code) = if let Some(pos) = stdout
        .windows(marker.len())
        .rposition(|window| window == marker)
    {
        let code_slice = &stdout[pos + marker.len()..];
        let code_str = String::from_utf8_lossy(code_slice);
        let code = code_str.trim().parse::<u16>().unwrap_or(0);
        (&stdout[..pos], code)
    } else {
        (stdout.as_slice(), 200)
    };

    if status_code >= 400 || status_code == 0 {
        let preview_lossy = String::from_utf8_lossy(resp_bytes);
        let preview: String = preview_lossy.trim().chars().take(200).collect();
        return Err(format!("HTTP {status_code}: {preview}"));
    }

    Ok((status_code, resp_bytes.to_vec()))
}

/// Zero-extra-crate HTTPS JSON bridge backed by `curl.exe` (Windows) or `curl` (Unix).
pub fn curl_json(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    timeout_s: u32,
) -> Result<Value, String> {
    let (status_code, raw_bytes) = curl_bytes(method, url, headers, body, timeout_s)?;
    let stdout = String::from_utf8_lossy(&raw_bytes);
    let resp_body = stdout.trim();

    if resp_body.is_empty() {
        return Ok(json!({ "ok": true, "status": status_code }));
    }

    match serde_json::from_str::<Value>(resp_body) {
        Ok(v) => Ok(v),
        Err(_) => Ok(json!({ "ok": true, "status": status_code, "raw": resp_body })),
    }
}

/// Strict HTTPS JSON bridge that fails on empty or non-JSON responses (in addition to HTTP >= 400).
pub fn curl_json_strict(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    timeout_s: u32,
) -> Result<Value, String> {
    let (_status_code, raw_bytes) = curl_bytes(method, url, headers, body, timeout_s)?;
    let stdout = String::from_utf8_lossy(&raw_bytes);
    let resp_body = stdout.trim();
    if resp_body.is_empty() {
        return Err("empty JSON response body".to_string());
    }
    serde_json::from_str::<Value>(resp_body)
        .map_err(|e| format!("invalid JSON response: {e}"))
}

/// Strict HTTPS multipart/form-data JSON bridge backed by `curl.exe` / `curl`.
pub fn curl_multipart_json_strict(
    url: &str,
    headers: &[(&str, String)],
    boundary: &str,
    multipart_body: &[u8],
    timeout_s: u32,
) -> Result<Value, String> {
    let clean_url = validate_http_url(url)?;
    let bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(bin);
    cmd.arg("--silent")
        .arg("--show-error")
        .arg("--location")
        .arg("--proto")
        .arg("=http,https")
        .arg("--proto-redir")
        .arg("=http,https")
        .arg("--max-time")
        .arg(timeout_s.max(1).to_string())
        .arg("-X")
        .arg("POST")
        .arg("--write-out")
        .arg(format!("{HTTP_STATUS_MARKER}%{{http_code}}"))
        .arg("-H")
        .arg(format!("Content-Type: multipart/form-data; boundary={boundary}"))
        .arg("--data-binary")
        .arg("@-");

    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }

    cmd.arg("--")
        .arg(clean_url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to invoke {bin}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(multipart_body)
            .map_err(|e| format!("failed to pipe multipart body to {bin}: {e}"))?;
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

    let stdout = &output.stdout;
    let marker = HTTP_STATUS_MARKER.as_bytes();
    let (resp_bytes, status_code) = if let Some(pos) = stdout
        .windows(marker.len())
        .rposition(|window| window == marker)
    {
        let code_slice = &stdout[pos + marker.len()..];
        let code = String::from_utf8_lossy(code_slice)
            .trim()
            .parse::<u16>()
            .unwrap_or(0);
        (&stdout[..pos], code)
    } else {
        (stdout.as_slice(), 200)
    };
    if status_code >= 400 || status_code == 0 {
        let preview_lossy = String::from_utf8_lossy(resp_bytes);
        let preview: String = preview_lossy.trim().chars().take(200).collect();
        return Err(format!("HTTP {status_code}: {preview}"));
    }
    let text = String::from_utf8_lossy(resp_bytes);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty JSON response body".to_string());
    }
    serde_json::from_str::<Value>(trimmed).map_err(|e| format!("invalid JSON response: {e}"))
}

fn build_minimal_png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&[180, 180, 180, 255]);
    }
    out
}

/// Build an RFC 7578 `multipart/form-data` body for Forge3D `/api/jobs`.
pub fn build_forge3d_multipart_body(
    image_bytes: &[u8],
    preset: &str,
    height: &str,
    name: &str,
) -> (String, Vec<u8>) {
    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let boundary = format!("----AetherForge3dBoundary{seq}");
    let mut body = Vec::with_capacity(image_bytes.len() + 512);

    let push_field = |dst: &mut Vec<u8>, field: &str, val: &str| {
        dst.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        dst.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{field}\"\r\n\r\n").as_bytes(),
        );
        dst.extend_from_slice(val.as_bytes());
        dst.extend_from_slice(b"\r\n");
    };

    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"image\"; filename=\"input.png\"\r\nContent-Type: image/png\r\n\r\n",
    );
    body.extend_from_slice(image_bytes);
    body.extend_from_slice(b"\r\n");

    push_field(&mut body, "preset", preset);
    push_field(&mut body, "height", height);
    push_field(&mut body, "name", name);
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (boundary, body)
}

/// Build an SDXL / Flux tiling PBR ComfyUI workflow graph JSON.
pub fn build_comfyui_pbr_workflow_json(prompt: &str, mode: &str, model: &str) -> Value {
    let ckpt = if model.to_ascii_lowercase().contains("flux") {
        "flux1-dev-fp8.safetensors"
    } else {
        "sd_xl_base_1.0.safetensors"
    };
    let tiling_suffix = if mode.eq_ignore_ascii_case("pbr_texture")
        || mode.eq_ignore_ascii_case("text_to_texture")
    {
        ", seamless tileable PBR texture, flat orthographic lighting, diffuse albedo, normal, roughness"
    } else {
        ", high detail game concept art"
    };
    let full_prompt = format!("{prompt}{tiling_suffix}");
    json!({
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "seed": 42,
                "steps": 20,
                "cfg": 7.0,
                "sampler_name": "euler",
                "scheduler": "normal",
                "denoise": 1.0,
                "model": ["4", 0],
                "positive": ["6", 0],
                "negative": ["7", 0],
                "latent_image": ["5", 0]
            }
        },
        "4": {
            "class_type": "CheckpointLoaderSimple",
            "inputs": { "ckpt_name": ckpt }
        },
        "5": {
            "class_type": "EmptyLatentImage",
            "inputs": { "width": 1024, "height": 1024, "batch_size": 1 }
        },
        "6": {
            "class_type": "CLIPTextEncode",
            "inputs": { "text": full_prompt, "clip": ["4", 1] }
        },
        "7": {
            "class_type": "CLIPTextEncode",
            "inputs": { "text": "blurry, watermark, seam, perspective distortion", "clip": ["4", 1] }
        },
        "8": {
            "class_type": "VAEDecode",
            "inputs": { "samples": ["3", 0], "vae": ["4", 2] }
        },
        "9": {
            "class_type": "SaveImage",
            "inputs": { "filename_prefix": "aether_pbr", "images": ["8", 0] }
        }
    })
}

fn url_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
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
        "done": true,
        "reply": reply,
        "tool_calls": tool_calls,
    })
}

fn plan_deterministic_with_history(history: &[ChatMessage], engine_introspect: &Value) -> Value {
    let last_user_idx = history.iter().rposition(|m| m.role == ChatRole::User);
    let has_tool_after_user = last_user_idx.is_some_and(|idx| {
        history[idx + 1..].iter().any(|m| m.role == ChatRole::Tool)
    });
    if has_tool_after_user {
        return json!({
            "ok": true,
            "provider": "builtin_planner",
            "model": "aether-deterministic-v1",
            "mode": "deterministic_planner",
            "done": true,
            "reply": "Completed planned Aether MCP tool calls for this turn.",
            "tool_calls": [],
        });
    }

    let latest_user = last_user_idx
        .and_then(|idx| history.get(idx))
        .map(|m| m.content.as_str())
        .unwrap_or("");
    if history.len() > 1 {
        let lower = latest_user.to_ascii_lowercase();
        let has_domain_kw = contains_any(
            &lower,
            &[
                "biped", "animation", "sprint", "walk", "run", "character", "shooter", "ik",
                "recoil", "fire weapon", "path trac", "pathtrac", "4-bounce", "bounce",
                "ray trac", "rt gi", "golden hour", "god-ray", "godray", "god ray",
                "ultra cinema", "aces", "bloom", "storm", "thunder", "rain", "snow",
                "blizzard", "courtyard", "medieval", "castle", "dungeon", "forest",
                "build a", "create a world", "cabin", "campfire", "hearth", "bunker",
                "sandbag", "shelter", "port", "unity", "unreal", "godot", "bevy",
                "migrate", "point light", "warm light", "dramatic", "torch", "lamp",
                "lantern", "sponza", "openxr", "headset", "package", "cook", "export game",
            ],
        );
        if !has_domain_kw
            && (lower.contains("inspect")
                || lower.contains("observe")
                || lower.contains("check")
                || lower.contains("status"))
        {
            return json!({
                "ok": true,
                "provider": "builtin_planner",
                "model": "aether-deterministic-v1",
                "mode": "deterministic_planner",
                "done": true,
                "reply": "Planned 2 Aether MCP tool call(s): inspected scene state and captured compact observation.",
                "tool_calls": [
                    { "tool": "native_engine_introspect", "args": {} },
                    { "tool": "observe", "args": { "compact": true } }
                ],
            });
        }
    }
    plan_deterministic(latest_user, engine_introspect)
}

fn parse_llm_plan_json(raw: &str) -> Result<(String, Vec<Value>, bool), String> {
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
    let done = parsed.get("done").and_then(Value::as_bool).unwrap_or(false);
    Ok((reply, calls, done))
}

fn extract_remote_status(provider: &str, resp: &Value) -> String {
    match provider {
        "tripo" => resp
            .pointer("/data/status")
            .and_then(Value::as_str)
            .or_else(|| resp.get("status").and_then(Value::as_str))
            .unwrap_or("unknown")
            .to_string(),
        "skybox" => resp
            .get("status")
            .and_then(Value::as_str)
            .or_else(|| resp.pointer("/request/status").and_then(Value::as_str))
            .unwrap_or("unknown")
            .to_string(),
        _ => resp
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
    }
}

fn extract_download_info(
    provider: &str,
    base: &str,
    task_id: &str,
    resp: &Value,
    headers: &[(&str, String)],
) -> (Option<String>, &'static str, AssetKind) {
    match provider {
        "meshy" => {
            let url = resp
                .pointer("/model_urls/glb")
                .and_then(Value::as_str)
                .or_else(|| resp.get("model_url").and_then(Value::as_str))
                .map(ToString::to_string);
            (url, "glb", AssetKind::MeshGlb)
        }
        "tripo" => {
            let url = resp
                .pointer("/data/output/model")
                .and_then(Value::as_str)
                .or_else(|| resp.pointer("/data/output/pbr_model").and_then(Value::as_str))
                .or_else(|| resp.pointer("/output/model").and_then(Value::as_str))
                .map(ToString::to_string);
            (url, "glb", AssetKind::MeshGlb)
        }
        "rodin" => {
            let mut url = resp
                .pointer("/list/0/url")
                .and_then(Value::as_str)
                .or_else(|| resp.pointer("/jobs/0/url").and_then(Value::as_str))
                .or_else(|| resp.pointer("/model_urls/glb").and_then(Value::as_str))
                .or_else(|| resp.pointer("/output/model").and_then(Value::as_str))
                .or_else(|| resp.get("download_url").and_then(Value::as_str))
                .or_else(|| resp.get("url").and_then(Value::as_str))
                .map(ToString::to_string);
            if url.is_none() && !task_id.is_empty() {
                let dl_endpoint = format!("{base}/download");
                if let Ok(dl_resp) = curl_json(
                    "POST",
                    &dl_endpoint,
                    headers,
                    Some(&json!({ "task_uuid": task_id })),
                    8,
                ) {
                    url = dl_resp
                        .pointer("/list/0/url")
                        .and_then(Value::as_str)
                        .or_else(|| dl_resp.get("url").and_then(Value::as_str))
                        .map(ToString::to_string);
                }
            }
            (url, "glb", AssetKind::MeshGlb)
        }
        "skybox" => {
            let url = resp
                .get("file_url")
                .and_then(Value::as_str)
                .or_else(|| resp.pointer("/request/file_url").and_then(Value::as_str))
                .map(ToString::to_string);
            (url, "hdr", AssetKind::HdriPanorama)
        }
        _ => (None, "bin", AssetKind::LocalProcedural),
    }
}

/// Sanitize a filename / task id component by removing path separators, `..`, and unsafe characters.
pub fn sanitize_filename(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.chars() {
        if out.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch == '.' && !out.ends_with('.') {
            out.push('.');
        } else {
            out.push('_');
        }
    }
    let collapsed = out.replace("..", "_");
    let trimmed = collapsed.trim_matches(|c| c == '.' || c == '_');
    if trimmed.is_empty() {
        "asset".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Pure-Rust RFC 4648 standard Base64 encoder.
pub(crate) fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

/// Pure-Rust RFC 4648 standard Base64 decoder.
fn b64_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let val = |c: u8| -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte '{}'", c as char)),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.as_chunks::<4>().0 {
        let pad = usize::from(chunk[2] == b'=') + usize::from(chunk[3] == b'=');
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        out.push((a << 2) | (b >> 4));
        if pad < 2 {
            out.push((b << 4) | (c >> 2));
        }
        if pad < 1 {
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

// ============================================================================
// M3.3 Async BYOK Asset Generation Job Pipeline (`M3-F11`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    MeshGlb,
    AudioWav,
    HdriPanorama,
    TexturePng,
    LocalProcedural,
}

impl AssetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::MeshGlb => "glb",
            Self::AudioWav => "wav",
            Self::HdriPanorama => "hdr",
            Self::TexturePng => "png",
            Self::LocalProcedural => "local_procedural",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetGenRequest {
    pub provider: String,
    pub prompt: String,
    pub mode: String,
    pub image_url: Option<String>,
    pub name: Option<String>,
    pub pos: [f32; 3],
    pub tags: Vec<String>,
    pub auto_import: bool,
    pub poll_timeout_s: u32,
    pub cache_dir: Option<PathBuf>,
}

impl Default for AssetGenRequest {
    fn default() -> Self {
        Self {
            provider: "local_procedural".to_string(),
            prompt: String::new(),
            mode: "text_to_3d".to_string(),
            image_url: None,
            name: None,
            pos: [0.0, 0.0, 0.0],
            tags: vec!["ai_generated".to_string()],
            auto_import: true,
            poll_timeout_s: 30,
            cache_dir: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetGenJobStatus {
    Queued,
    Submitting,
    Polling { attempts: u32, remote_status: String },
    Downloading { download_url: String },
    ReadyToImport { local_path: PathBuf, kind: AssetKind, bytes_len: usize },
    Imported { local_path: PathBuf, kind: AssetKind, report: Value },
    Failed { error: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetGenJob {
    pub job_id: String,
    pub provider: String,
    pub prompt: String,
    pub mode: String,
    pub task_id: Option<String>,
    pub poll_url: Option<String>,
    pub name: String,
    pub pos: [f32; 3],
    pub tags: Vec<String>,
    pub auto_import: bool,
    pub status: AssetGenJobStatus,
    pub suggested_tool_call: Option<Value>,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}

/// Non-blocking background asset job tracker used by `HostCore` & `/api/ai/assets/*`.
#[derive(Debug, Clone, Default)]
pub struct AssetGenManager {
    jobs: Arc<Mutex<BTreeMap<String, AssetGenJob>>>,
    next_seq: Arc<AtomicU64>,
}

impl AssetGenManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_job(&self, hub: &AiHub, req: AssetGenRequest) -> Result<String, String> {
        let clean_prompt = req.prompt.trim().to_string();
        if clean_prompt.is_empty() {
            return Err("asset generation prompt must not be empty".to_string());
        }
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let job_id = format!("job_{}_{}", sanitize_filename(&req.provider), seq);
        let default_name = req.name.clone().unwrap_or_else(|| {
            format!(
                "AI_{}",
                sanitize_filename(&clean_prompt.chars().take(24).collect::<String>())
            )
        });
        let now = unix_now();
        let initial_job = AssetGenJob {
            job_id: job_id.clone(),
            provider: req.provider.trim().to_ascii_lowercase(),
            prompt: clean_prompt.clone(),
            mode: if req.mode.trim().is_empty() {
                "text_to_3d".to_string()
            } else {
                req.mode.trim().to_string()
            },
            task_id: None,
            poll_url: None,
            name: default_name,
            pos: req.pos,
            tags: req.tags.clone(),
            auto_import: req.auto_import,
            status: AssetGenJobStatus::Queued,
            suggested_tool_call: None,
            created_at_unix: now,
            updated_at_unix: now,
        };
        if let Ok(mut map) = self.jobs.lock() {
            map.insert(job_id.clone(), initial_job);
        }

        let hub_snap = hub.clone();
        let jobs_ref = Arc::clone(&self.jobs);
        let jid = job_id.clone();

        std::thread::spawn(move || {
            let update_job = |f: &dyn Fn(&mut AssetGenJob)| {
                if let Ok(mut map) = jobs_ref.lock() {
                    if let Some(job) = map.get_mut(&jid) {
                        f(job);
                        job.updated_at_unix = unix_now();
                    }
                }
            };

            update_job(&|j| j.status = AssetGenJobStatus::Submitting);

            let prov = req.provider.trim().to_ascii_lowercase();
            let cache_override = req.cache_dir.as_deref();
            let submit_res = hub_snap.generate_asset_with_options(
                &prov,
                &clean_prompt,
                &req.mode,
                req.image_url.as_deref(),
                cache_override,
                true,
            );

            let submit = match submit_res {
                Ok(v) => v,
                Err(err) => {
                    update_job(&|j| j.status = AssetGenJobStatus::Failed { error: err.clone() });
                    return;
                }
            };

            if !submit["ok"].as_bool().unwrap_or(false) {
                let err = submit["message"]
                    .as_str()
                    .unwrap_or("asset submission failed")
                    .to_string();
                update_job(&|j| j.status = AssetGenJobStatus::Failed { error: err.clone() });
                return;
            }

            if prov == "local_procedural" || prov == "forge3d_local" {
                if let Some(dl_path) = submit["downloaded_path"].as_str() {
                    let bytes_len = submit["bytes_len"].as_u64().unwrap_or(0) as usize;
                    update_job(&|j| {
                        j.task_id = submit["task_id"].as_str().map(ToString::to_string);
                        j.poll_url = submit["poll_url"].as_str().map(ToString::to_string);
                        j.status = AssetGenJobStatus::ReadyToImport {
                            local_path: PathBuf::from(dl_path),
                            kind: AssetKind::MeshGlb,
                            bytes_len,
                        };
                    });
                    return;
                }
                let suggested = submit.get("suggested_tool_call").cloned();
                update_job(&|j| {
                    j.suggested_tool_call = suggested.clone();
                    j.status = AssetGenJobStatus::ReadyToImport {
                        local_path: PathBuf::from(&prov),
                        kind: AssetKind::LocalProcedural,
                        bytes_len: 0,
                    };
                });
                return;
            }

            if prov == "comfyui_local" {
                if let Some(dl_path) = submit["downloaded_path"].as_str() {
                    let bytes_len = submit["bytes_len"].as_u64().unwrap_or(0) as usize;
                    update_job(&|j| {
                        j.task_id = submit["task_id"].as_str().map(ToString::to_string);
                        j.poll_url = submit["poll_url"].as_str().map(ToString::to_string);
                        j.status = AssetGenJobStatus::ReadyToImport {
                            local_path: PathBuf::from(dl_path),
                            kind: AssetKind::TexturePng,
                            bytes_len,
                        };
                    });
                    return;
                }
            }

            if prov == "elevenlabs" {
                if let Some(dl_path) = submit["downloaded_path"].as_str() {
                    let bytes_len = submit["bytes_len"].as_u64().unwrap_or(0) as usize;
                    update_job(&|j| {
                        j.status = AssetGenJobStatus::ReadyToImport {
                            local_path: PathBuf::from(dl_path),
                            kind: AssetKind::AudioWav,
                            bytes_len,
                        };
                    });
                } else {
                    update_job(&|j| {
                        j.status = AssetGenJobStatus::Failed {
                            error: "elevenlabs did not return a WAV path".to_string(),
                        };
                    });
                }
                return;
            }

            let task_id = submit["task_id"].as_str().unwrap_or("").to_string();
            let poll_url = submit["poll_url"].as_str().map(ToString::to_string);
            let remote_status = submit["status"].as_str().unwrap_or("pending").to_string();
            update_job(&|j| {
                j.task_id = Some(task_id.clone());
                j.poll_url = poll_url.clone();
                j.status = AssetGenJobStatus::Polling {
                    attempts: 0,
                    remote_status: remote_status.clone(),
                };
            });

            match hub_snap.poll_and_download_asset(
                &prov,
                &task_id,
                poll_url.as_deref(),
                cache_override,
                true,
                req.poll_timeout_s.clamp(1, 300),
            ) {
                Ok(polled) => {
                    if let Some(dl_path) = polled["downloaded_path"].as_str() {
                        let bytes_len = polled["bytes_len"].as_u64().unwrap_or(0) as usize;
                        let kind = match polled["asset_kind"].as_str().unwrap_or("glb") {
                            "wav" => AssetKind::AudioWav,
                            "hdr" => AssetKind::HdriPanorama,
                            "png" => AssetKind::TexturePng,
                            "local_procedural" => AssetKind::LocalProcedural,
                            _ => AssetKind::MeshGlb,
                        };
                        update_job(&|j| {
                            j.status = AssetGenJobStatus::ReadyToImport {
                                local_path: PathBuf::from(dl_path),
                                kind,
                                bytes_len,
                            };
                        });
                    } else if polled["pending"].as_bool().unwrap_or(false) {
                        let remote_st = polled["status"].as_str().unwrap_or("pending");
                        let attempts = polled["attempts"].as_u64().unwrap_or(0);
                        update_job(&|j| {
                            j.status = AssetGenJobStatus::Failed {
                                error: format!(
                                    "job '{}' timed out after {} poll attempt(s) (last status: '{}')",
                                    task_id, attempts, remote_st
                                ),
                            };
                        });
                    } else {
                        update_job(&|j| {
                            j.status = AssetGenJobStatus::Failed {
                                error: format!(
                                    "job '{}' completed without downloadable asset URL",
                                    task_id
                                ),
                            };
                        });
                    }
                }
                Err(err) => {
                    update_job(&|j| j.status = AssetGenJobStatus::Failed { error: err.clone() });
                }
            }
        });

        Ok(job_id)
    }

    pub fn job(&self, job_id: &str) -> Option<AssetGenJob> {
        self.jobs.lock().ok().and_then(|m| m.get(job_id).cloned())
    }

    pub fn list_jobs(&self) -> Vec<AssetGenJob> {
        self.jobs
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn ready_auto_import_jobs(&self) -> Vec<AssetGenJob> {
        self.jobs
            .lock()
            .map(|m| {
                m.values()
                    .filter(|j| {
                        j.auto_import && matches!(j.status, AssetGenJobStatus::ReadyToImport { .. })
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn mark_imported(
        &self,
        job_id: &str,
        local_path: PathBuf,
        kind: AssetKind,
        report: Value,
    ) {
        if let Ok(mut map) = self.jobs.lock() {
            if let Some(job) = map.get_mut(job_id) {
                job.status = AssetGenJobStatus::Imported {
                    local_path,
                    kind,
                    report,
                };
                job.updated_at_unix = unix_now();
            }
        }
    }

    pub fn mark_failed(&self, job_id: &str, error: String) {
        if let Ok(mut map) = self.jobs.lock() {
            if let Some(job) = map.get_mut(job_id) {
                job.status = AssetGenJobStatus::Failed { error };
                job.updated_at_unix = unix_now();
            }
        }
    }
}

// ============================================================================
// M3.3 Multi-Turn Stateful Agentic Chat Session (`M3-F10`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatToolCall {
    pub id: String,
    pub tool: String,
    pub args: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatToolResult {
    pub call_id: String,
    pub tool: String,
    pub ok: bool,
    pub output: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    pub tool_calls: Vec<ChatToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub timestamp_unix: u64,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            timestamp_unix: unix_now(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            timestamp_unix: unix_now(),
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ChatToolCall>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
            tool_name: None,
            timestamp_unix: unix_now(),
        }
    }

    pub fn tool_result(
        call_id: impl Into<String>,
        tool: impl Into<String>,
        output: &Value,
    ) -> Self {
        Self {
            role: ChatRole::Tool,
            content: serde_json::to_string(output).unwrap_or_else(|_| "{}".to_string()),
            tool_calls: Vec::new(),
            tool_call_id: Some(call_id.into()),
            tool_name: Some(tool.into()),
            timestamp_unix: unix_now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentChatSession {
    pub session_id: String,
    pub provider: String,
    pub model: Option<String>,
    pub system_prompt: String,
    pub messages: Vec<ChatMessage>,
    pub active_tx_id: Option<u64>,
    pub last_committed_tx_id: Option<u64>,
    pub aborted: bool,
    pub created_at_unix: u64,
    pub updated_at_unix: u64,
}

impl AgentChatSession {
    pub fn new(
        session_id: impl Into<String>,
        provider: impl Into<String>,
        model: Option<String>,
        system_prompt: Option<String>,
    ) -> Self {
        let now = unix_now();
        Self {
            session_id: session_id.into(),
            provider: provider.into(),
            model,
            system_prompt: system_prompt.unwrap_or_default(),
            messages: Vec::new(),
            active_tx_id: None,
            last_committed_tx_id: None,
            aborted: false,
            created_at_unix: now,
            updated_at_unix: now,
        }
    }

    pub fn append_message(&mut self, msg: ChatMessage) {
        self.messages.push(msg);
        self.updated_at_unix = unix_now();
    }

    pub fn clear_messages(&mut self) {
        self.messages.clear();
        self.aborted = false;
        self.updated_at_unix = unix_now();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTurnReport {
    pub ok: bool,
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub mode: String,
    pub fallback: bool,
    pub fallback_reason: Option<String>,
    pub reply: String,
    pub tool_calls: Vec<Value>,
    pub executed_tools: Vec<Value>,
    pub rounds: usize,
    pub message_count: usize,
    pub tx_id: Option<u64>,
    pub rolled_back: bool,
    pub aborted: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AgentChatManager {
    sessions: BTreeMap<String, AgentChatSession>,
    next_seq: u64,
}

impl AgentChatManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_session(
        &mut self,
        session_id: Option<&str>,
        provider: &str,
        model: Option<&str>,
        system_prompt: Option<&str>,
    ) -> AgentChatSession {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                self.next_seq += 1;
                format!("chat_{}_{}", unix_now(), self.next_seq)
            });
        let prov = if provider.trim().is_empty() {
            "builtin_planner".to_string()
        } else {
            provider.trim().to_ascii_lowercase()
        };
        let sess = AgentChatSession::new(
            sid.clone(),
            prov,
            model.map(ToString::to_string),
            system_prompt.map(ToString::to_string),
        );
        self.sessions.insert(sid, sess.clone());
        sess
    }

    pub fn get_or_create_session(
        &mut self,
        session_id: &str,
        provider: &str,
        model: Option<&str>,
        system_prompt: Option<&str>,
    ) -> &mut AgentChatSession {
        if !self.sessions.contains_key(session_id) {
            self.create_session(Some(session_id), provider, model, system_prompt);
        }
        let sess = self.sessions.get_mut(session_id).expect("session inserted");
        if !provider.trim().is_empty() {
            sess.provider = provider.trim().to_ascii_lowercase();
        }
        if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
            sess.model = Some(m.to_string());
        }
        if let Some(sp) = system_prompt.map(str::trim).filter(|s| !s.is_empty()) {
            sess.system_prompt = sp.to_string();
        }
        sess
    }

    pub fn get_session(&self, session_id: &str) -> Option<&AgentChatSession> {
        self.sessions.get(session_id)
    }

    pub fn get_session_mut(&mut self, session_id: &str) -> Option<&mut AgentChatSession> {
        self.sessions.get_mut(session_id)
    }

    pub fn list_sessions(&self) -> Vec<&AgentChatSession> {
        self.sessions.values().collect()
    }

    pub fn clear_session(&mut self, session_id: &str) -> bool {
        if let Some(sess) = self.sessions.get_mut(session_id) {
            sess.clear_messages();
            true
        } else {
            false
        }
    }

    pub fn delete_session(&mut self, session_id: &str) -> bool {
        self.sessions.remove(session_id).is_some()
    }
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
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("forge3d"));
            if let Some(p1) = dir.parent() {
                candidates.push(p1.join("forge3d"));
                if let Some(p2) = p1.parent() {
                    candidates.push(p2.join("forge3d"));
                    if let Some(p3) = p2.parent() {
                        candidates.push(p3.join("forge3d"));
                    }
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("forge3d"));
        if let Some(p1) = cwd.parent() {
            candidates.push(p1.join("forge3d"));
            if let Some(p2) = p1.parent() {
                candidates.push(p2.join("forge3d"));
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        candidates.push(PathBuf::from(home).join("Projects").join("forge3d"));
    }
    candidates.into_iter().find(|p| p.exists())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn default_ai_cache_dir_for_vault(vault_path: &Path) -> PathBuf {
    if let Ok(env_dir) = std::env::var("AETHER_AI_CACHE_DIR") {
        if !env_dir.trim().is_empty() {
            return PathBuf::from(env_dir.trim());
        }
    }
    vault_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("generated_assets")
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

        // Verify zero plaintext key bytes on disk
        let disk_text = fs::read_to_string(&path).expect("vault file must exist");
        assert!(!disk_text.contains(raw_secret));
        assert!(!disk_text.contains("\"api_key\""));
        assert!(!hub.has_plaintext_keys_on_disk());
        #[cfg(windows)]
        assert!(disk_text.contains("\"api_key_dpapi\""));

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
    fn fallback_and_base64_roundtrip_and_sanitize() {
        for sample in [b"".as_slice(), b"a", b"ab", b"abc", b"hello DPAPI!"] {
            let enc = b64_encode(sample);
            let dec = b64_decode(&enc).expect("b64 decode");
            assert_eq!(dec, sample);
        }
        let secret = "sk-ant-secret-key-0123456789";
        let enc = fallback_protect(secret);
        assert!(!enc.contains(secret));
        assert_eq!(fallback_unprotect(&enc).unwrap(), secret);

        assert_eq!(sanitize_filename("../../etc/passwd\0.glb"), "etc_passwd_.glb");
        assert_eq!(sanitize_filename("..///\\\\"), "asset");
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

    #[test]
    fn local_ollama_base_normalizes_host_root_and_preserves_custom_paths() {
        assert_eq!(
            normalize_local_ollama_base("http://127.0.0.1:11434"),
            "http://127.0.0.1:11434/v1"
        );
        assert_eq!(
            normalize_local_ollama_base("http://127.0.0.1:11434/"),
            "http://127.0.0.1:11434/v1"
        );
        assert_eq!(
            normalize_local_ollama_base("http://127.0.0.1:9999/ollama/v1"),
            "http://127.0.0.1:9999/ollama/v1"
        );
    }

    #[test]
    fn provider_catalog_remains_11_while_local_service_catalog_exposes_comfyui() {
        assert_eq!(PROVIDER_CATALOG.len(), 11);
        assert_eq!(LOCAL_SERVICE_CATALOG.len(), 1);
        let comfy = find_provider("comfyui_local").expect("comfyui_local must be resolvable");
        assert_eq!(comfy.default_base_url, "http://127.0.0.1:8189");
        assert_eq!(comfy.env_var, Some("COMFYUI_URL"));
        assert!(!comfy.requires_key);

        let path = temp_vault_path("local_services");
        let hub = AiHub::new_offline(path.clone());
        let list = hub.list_accounts_json();
        assert_eq!(list["total_providers"], 11);
        let local_services = list["local_services"].as_array().unwrap();
        assert_eq!(local_services.len(), 1);
        assert_eq!(local_services[0]["id"], "comfyui_local");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn banned_chord_and_tangoflux_models_are_rejected() {
        let path = temp_vault_path("banned_models");
        let mut hub = AiHub::new_offline(path.clone());

        for bad in [
            "chord",
            "ubisoft-laforge-chord",
            "comfyui-chord",
            "ubisoft_chord",
            "tangoflux",
            "Generate PBR using Ubisoft-LaForge-Chord",
        ] {
            assert!(check_banned_local_model(bad).is_err(), "expected rejection for {bad}");
            let err = hub
                .generate_asset("comfyui_local", bad, "text_to_texture", None)
                .unwrap_err();
            assert!(err.contains("banned"), "{err}");
        }

        for allowed in [
            "harpsichord",
            "ornate baroque harpsichord texture",
            "monochord instrument prop",
        ] {
            assert!(
                check_banned_local_model(allowed).is_ok(),
                "expected allowed prompt/model for {allowed}"
            );
        }

        let err_signin = hub
            .sign_in("comfyui_local", "", None, Some("ubisoft-laforge-chord"))
            .unwrap_err();
        assert!(err_signin.contains("banned"), "{err_signin}");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn forge3d_multipart_builder_and_comfyui_workflow_are_valid() {
        let png_bytes = build_minimal_png_bytes();
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let (boundary, body) = build_forge3d_multipart_body(&png_bytes, "game", "1.0", "crate_prop");
        let body_str = String::from_utf8_lossy(&body);
        assert!(body_str.contains(&format!("--{boundary}")));
        assert!(body_str.contains("name=\"image\"; filename=\"input.png\""));
        assert!(body_str.contains("name=\"preset\"\r\n\r\ngame"));
        assert!(body_str.contains("name=\"height\"\r\n\r\n1.0"));
        assert!(body_str.contains("name=\"name\"\r\n\r\ncrate_prop"));

        let wf = build_comfyui_pbr_workflow_json("weathered mossy brick wall", "pbr_texture", "sdxl_tiling_pbr");
        assert_eq!(wf["4"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(wf["9"]["class_type"], "SaveImage");
        assert!(wf["6"]["inputs"]["text"]
            .as_str()
            .unwrap()
            .contains("weathered mossy brick wall"));
    }

    fn encode_test_rgba_png(w: u32, h: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            data.extend_from_slice(&[r, g, b, 255]);
        }
        writer.write_image_data(&data).unwrap();
        drop(writer);
        out
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> (String, String) {
        use std::io::Read;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            match stream.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if buf.len() >= he + content_len {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let he = header_end.unwrap_or(buf.len());
        let hdr = String::from_utf8_lossy(&buf[..he]).to_string();
        let body_end = (he + content_len).min(buf.len());
        let body = String::from_utf8_lossy(&buf[he..body_end]).to_string();
        (hdr, body)
    }

    #[test]
    fn vlm_image_validation_and_4k_downscale_to_1080p() {
        let empty_req = VlmCritiqueRequest {
            provider: "local_ollama".into(),
            model: None,
            fallback_provider: None,
            prompt: "check".into(),
            image_bytes: Vec::new(),
            mime_type: "image/png".into(),
            width: 0,
            height: 0,
        };
        assert!(prepare_vlm_image(&empty_req).unwrap_err().contains("empty"));

        let bad_magic = VlmCritiqueRequest {
            image_bytes: b"NOT_AN_IMAGE_AT_ALL".to_vec(),
            ..empty_req.clone()
        };
        assert!(prepare_vlm_image(&bad_magic)
            .unwrap_err()
            .contains("magic bytes"));

        let corrupt_png = VlmCritiqueRequest {
            image_bytes: b"\x89PNG\r\n\x1a\nCORRUPT".to_vec(),
            ..empty_req.clone()
        };
        assert!(prepare_vlm_image(&corrupt_png).is_err());

        let oversized = VlmCritiqueRequest {
            image_bytes: vec![0u8; MAX_VLM_IMAGE_BYTES + 1],
            ..empty_req.clone()
        };
        assert!(prepare_vlm_image(&oversized)
            .unwrap_err()
            .contains("exceeds"));

        // 2560x1440 image should downscale to <= 1920x1080 and measure dark-frame luma accurately
        let png_1440p = encode_test_rgba_png(2560, 1440, 2, 2, 2);
        let prepared = prepare_vlm_image(&VlmCritiqueRequest {
            image_bytes: png_1440p,
            width: 2560,
            height: 1440,
            ..empty_req
        })
        .expect("1440p PNG should decode and downscale");
        assert_eq!(prepared.mime_type, "image/png");
        assert!(prepared.width <= 1920 && prepared.height <= 1080);
        assert_eq!(prepared.width, 1920);
        assert_eq!(prepared.height, 1080);
        assert!(prepared.near_black_fraction > 0.99);
        assert!(prepared.mean_luma < 0.02);
    }

    #[test]
    fn vlm_response_parser_handles_fenced_json_flags_and_prose() {
        let fenced = "```json\n{\"passed\": false, \"summary\": \"HUD overlaps\", \"visual_issues\": [{\"kind\": \"hud_overlap\", \"severity\": \"error\", \"description\": \"Minimap clips score\"}], \"dark_or_black_frame\": false}\n```";
        let (passed, issues, summary) = parse_vlm_critique_text(fenced).unwrap();
        assert!(!passed);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].kind, "hud_overlap");
        assert_eq!(summary, "HUD overlaps");

        let flag_only = r#"{"broken_textures_or_materials": true, "summary": "Magenta wall"}"#;
        let (passed2, issues2, _) = parse_vlm_critique_text(flag_only).unwrap();
        assert!(!passed2);
        assert!(issues2
            .iter()
            .any(|i| i.kind == "broken_textures_or_materials"));

        let prose = "The scene looks clean with clear lighting and no defects.";
        let (passed3, issues3, summary3) = parse_vlm_critique_text(prose).unwrap();
        assert!(passed3);
        assert!(issues3.is_empty());
        assert!(summary3.contains("clean"));
    }

    #[test]
    fn vlm_mock_http_ollama_default_model_and_503_invalid_json_fallbacks() {
        use std::io::Write;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let captured = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let captured_srv = Arc::clone(&captured);

        let srv = std::thread::spawn(move || {
            for idx in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let (hdr, body) = read_http_request(&mut stream);
                let first_line = hdr.lines().next().unwrap_or("").to_string();
                captured_srv.lock().unwrap().push((first_line.clone(), body));

                let (status, resp_body) = match idx {
                    // 0: local_ollama happy path
                    0 => (
                        "200 OK",
                        json!({
                            "choices": [{
                                "message": {
                                    "role": "assistant",
                                    "content": "{\"passed\": true, \"summary\": \"Frame looks crisp\", \"visual_issues\": []}"
                                }
                            }]
                        })
                        .to_string(),
                    ),
                    // 1: primary local_ollama HTTP 503
                    1 => ("503 Service Unavailable", r#"{"error":"vlm_busy"}"#.to_string()),
                    // 2: fallback openai_codex succeeds
                    2 => (
                        "200 OK",
                        json!({
                            "choices": [{
                                "message": {
                                    "role": "assistant",
                                    "content": "{\"passed\": false, \"summary\": \"Dark frame\", \"dark_or_black_frame\": true}"
                                }
                            }]
                        })
                        .to_string(),
                    ),
                    // 3: invalid JSON response on primary
                    _ => ("200 OK", "{not_valid_json!!!".to_string()),
                };
                let http = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(http.as_bytes());
                let _ = stream.flush();
            }
        });

        let vault = temp_vault_path("vlm_mock");
        let mut hub = AiHub::new_offline(vault.clone());
        let base = format!("http://{addr}");
        // Deliberately sign in local_ollama with coder model to confirm VLM defaults to qwen2.5vl:7b
        hub.sign_in(
            "local_ollama",
            "",
            Some(&format!("{base}/ollama/v1")),
            Some("qwen2.5-coder:14b-instruct-q4_K_M"),
        )
        .unwrap();
        hub.sign_in(
            "openai_codex",
            "sk-test-vlm-fallback",
            Some(&format!("{base}/openai/v1")),
            Some("gpt-5.2-codex"),
        )
        .unwrap();

        let png = encode_test_rgba_png(64, 64, 140, 160, 180);

        // Call 0: primary local_ollama succeeds with qwen2.5vl:7b + multimodal data URI
        let r0 = hub
            .critique_image_with_vlm(&VlmCritiqueRequest {
                provider: "local_ollama".into(),
                model: None,
                fallback_provider: Some("openai_codex".into()),
                prompt: "Verify lighting and HUD".into(),
                image_bytes: png.clone(),
                mime_type: "image/png".into(),
                width: 64,
                height: 64,
            })
            .expect("call 0 should succeed");
        assert!(r0.ok && r0.passed);
        assert!(!r0.fallback_used);
        assert_eq!(r0.provider_used, "local_ollama");
        assert_eq!(r0.model_used, "qwen2.5vl:7b");

        // Call 1 -> 2: primary returns 503, automatically falls back to openai_codex
        let r1 = hub
            .critique_image_with_vlm(&VlmCritiqueRequest {
                provider: "local_ollama".into(),
                model: None,
                fallback_provider: Some("openai_codex".into()),
                prompt: "Verify lighting".into(),
                image_bytes: png.clone(),
                mime_type: "image/png".into(),
                width: 64,
                height: 64,
            })
            .expect("fallback to openai_codex should succeed");
        assert!(r1.ok);
        assert!(!r1.passed);
        assert!(r1.fallback_used);
        assert_eq!(r1.provider_used, "openai_codex");
        assert!(r1
            .fallback_reason
            .as_deref()
            .unwrap_or("")
            .contains("503"));
        assert!(r1
            .visual_issues
            .iter()
            .any(|i| i.kind == "dark_or_black_frame"));

        // Call 3: invalid JSON with no fallback returns Err
        let r_err = hub
            .critique_image_with_vlm(&VlmCritiqueRequest {
                provider: "local_ollama".into(),
                model: None,
                fallback_provider: None,
                prompt: "Verify".into(),
                image_bytes: png,
                mime_type: "image/png".into(),
                width: 64,
                height: 64,
            })
            .unwrap_err();
        assert!(r_err.contains("invalid JSON"), "{r_err}");

        srv.join().unwrap();
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[0].0.contains("/ollama/v1/chat/completions"));
        assert!(reqs[0].1.contains("\"qwen2.5vl:7b\""));
        assert!(reqs[0].1.contains("data:image/png;base64,"));
        assert!(reqs[2].0.contains("/openai/v1/chat/completions"));

        let _ = fs::remove_file(&vault);
    }

    #[test]
    fn vlm_mock_http_anthropic_and_gemini_formats() {
        use std::io::Write;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let captured = Arc::new(Mutex::new(Vec::<(String, String, String)>::new()));
        let captured_srv = Arc::clone(&captured);

        let srv = std::thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let (hdr, body) = read_http_request(&mut stream);
                let first_line = hdr.lines().next().unwrap_or("").to_string();
                captured_srv.lock().unwrap().push((first_line, hdr, body));

                let resp_body = match idx {
                    0 => json!({
                        "id": "msg_vlm_1",
                        "content": [{
                            "type": "text",
                            "text": "{\"passed\": true, \"summary\": \"Claude VLM clean\", \"visual_issues\": []}"
                        }]
                    })
                    .to_string(),
                    _ => json!({
                        "candidates": [{
                            "content": {
                                "parts": [{
                                    "text": "{\"passed\": false, \"summary\": \"Gemini saw HUD overlap\", \"hud_overlap\": true}"
                                }]
                            }
                        }]
                    })
                    .to_string(),
                };
                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(http.as_bytes());
                let _ = stream.flush();
            }
        });

        let vault = temp_vault_path("vlm_claude_gemini");
        let mut hub = AiHub::new_offline(vault.clone());
        let base = format!("http://{addr}");
        hub.sign_in(
            "anthropic_claude",
            "sk-ant-test-vlm",
            Some(&format!("{base}/anthropic/v1")),
            Some("claude-sonnet-4-5"),
        )
        .unwrap();
        hub.sign_in(
            "google_gemini",
            "gm-test-vlm",
            Some(&format!("{base}/gemini/v1beta")),
            Some("gemini-2.5-pro"),
        )
        .unwrap();

        let png = encode_test_rgba_png(32, 32, 120, 130, 140);

        let rc = hub
            .critique_image_with_vlm(&VlmCritiqueRequest {
                provider: "anthropic_claude".into(),
                model: None,
                fallback_provider: None,
                prompt: "Check HUD".into(),
                image_bytes: png.clone(),
                mime_type: "image/png".into(),
                width: 32,
                height: 32,
            })
            .unwrap();
        assert!(rc.ok && rc.passed);
        assert_eq!(rc.provider_used, "anthropic_claude");

        let rg = hub
            .critique_image_with_vlm(&VlmCritiqueRequest {
                provider: "google_gemini".into(),
                model: None,
                fallback_provider: None,
                prompt: "Check HUD".into(),
                image_bytes: png,
                mime_type: "image/png".into(),
                width: 32,
                height: 32,
            })
            .unwrap();
        assert!(rg.ok && !rg.passed);
        assert_eq!(rg.provider_used, "google_gemini");
        assert!(rg.visual_issues.iter().any(|i| i.kind == "hud_overlap"));

        srv.join().unwrap();
        let reqs = captured.lock().unwrap();
        assert!(reqs[0].0.contains("/anthropic/v1/messages"));
        assert!(reqs[0].2.contains("\"type\":\"base64\""));
        assert!(reqs[0].2.contains("\"media_type\":\"image/png\""));
        assert!(reqs[1].0.contains("/gemini/v1beta/models/gemini-2.5-pro:generateContent"));
        assert!(reqs[1].2.contains("\"inline_data\""));

        let _ = fs::remove_file(&vault);
    }
}
