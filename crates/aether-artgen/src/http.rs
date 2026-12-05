//! Grok Imagine and Gemini. Compiled only with `--features http`.
//!
//! The locked `ureq` build has no TLS backend, so an HTTPS call fails before
//! any bytes are parsed. Tests call [`missing_key`] and never reach the socket.
//! Live calls need a TLS feature that is not in Cargo.lock.

use crate::image::{decode_image, RgbaImage};
use crate::provider::ImageProvider;
use crate::ArtError;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Grok,
    Gemini,
}

pub struct HttpProvider {
    pub remote: Remote,
}

impl ImageProvider for HttpProvider {
    fn name(&self) -> &'static str {
        match self.remote {
            Remote::Grok => "grok",
            Remote::Gemini => "gemini",
        }
    }

    fn generate(&self, prompt: &str, size: u32, seed: u64) -> Result<RgbaImage, ArtError> {
        let key = api_key(self.remote)?;
        let (url, body, auth) = request(self.remote, prompt, size, seed, &key);
        let bytes = post(&url, &auth, &body)?;
        let image = extract_image(&bytes)?;
        Ok(crate::image::resize(&image, size, size))
    }
}

fn api_key(remote: Remote) -> Result<String, ArtError> {
    let names: &[&str] = match remote {
        Remote::Grok => &["XAI_API_KEY", "GROK_API_KEY"],
        Remote::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
    };
    for name in names {
        if let Ok(value) = std::env::var(name) {
            let value = value.trim().to_string();
            if !value.is_empty() {
                return Ok(value);
            }
        }
    }
    Err(ArtError::source(format!(
        "missing API key ({}); no request was sent",
        names.join(" or ")
    )))
}

fn request(
    remote: Remote,
    prompt: &str,
    size: u32,
    seed: u64,
    key: &str,
) -> (String, String, String) {
    let prompted = format!("{prompt}\nseed:{seed}");
    match remote {
        Remote::Grok => {
            let model =
                std::env::var("AETHER_ARTGEN_GROK_MODEL").unwrap_or_else(|_| "grok-2-image".into());
            let body = serde_json::json!({
                "model": model,
                "prompt": prompted,
                "n": 1,
                "size": format!("{size}x{size}"),
                "response_format": "b64_json",
            });
            (
                "https://api.x.ai/v1/images/generations".into(),
                body.to_string(),
                format!("Bearer {key}"),
            )
        }
        Remote::Gemini => {
            let model = std::env::var("AETHER_ARTGEN_GEMINI_MODEL")
                .unwrap_or_else(|_| "gemini-2.5-flash-image".into());
            let body = serde_json::json!({
                "contents": [{ "parts": [{ "text": prompted }] }],
                "generationConfig": { "seed": seed },
            });
            (
                format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
                ),
                body.to_string(),
                key.to_string(),
            )
        }
    }
}

fn post(url: &str, auth: &str, body: &str) -> Result<Vec<u8>, ArtError> {
    let mut req = ureq::post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    if auth.starts_with("Bearer ") {
        req = req.header("Authorization", auth);
    } else {
        req = req.query("key", auth);
    }
    let response = req
        .send(body.as_bytes())
        .map_err(|err| ArtError::source(format!("image provider request failed: {err}")))?;
    response
        .into_body()
        .read_to_vec()
        .map_err(|err| ArtError::source(format!("image provider read failed: {err}")))
}

fn extract_image(bytes: &[u8]) -> Result<RgbaImage, ArtError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|err| ArtError::source(format!("image provider returned non-json: {err}")))?;
    let b64 = value
        .pointer("/data/0/b64_json")
        .and_then(|v| v.as_str())
        .or_else(|| inline_gemini(&value));
    let Some(b64) = b64 else {
        return Err(ArtError::source(
            "image provider response had no image payload",
        ));
    };
    let raw = decode_b64(b64).map_err(ArtError::source)?;
    decode_image(&raw).map_err(ArtError::source)
}

fn inline_gemini(value: &serde_json::Value) -> Option<&str> {
    let parts = value.pointer("/candidates/0/content/parts")?.as_array()?;
    for part in parts {
        if let Some(data) = part.pointer("/inlineData/data").and_then(|v| v.as_str()) {
            return Some(data);
        }
        if let Some(data) = part.pointer("/inline_data/data").and_then(|v| v.as_str()) {
            return Some(data);
        }
    }
    None
}

fn decode_b64(text: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' | b'-' => Ok(62),
            b'/' | b'_' => Ok(63),
            _ => Err("bad base64".into()),
        }
    }
    let cleaned: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if cleaned.len() % 4 == 1 {
        return Err("bad base64 length".into());
    }
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    let mut i = 0;
    while i + 4 <= cleaned.len() {
        let n = (u32::from(val(cleaned[i])?) << 18)
            | (u32::from(val(cleaned[i + 1])?) << 12)
            | (u32::from(val(cleaned[i + 2])?) << 6)
            | u32::from(val(cleaned[i + 3])?);
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
        i += 4;
    }
    let rest = cleaned.len() - i;
    if rest == 2 {
        let n = (u32::from(val(cleaned[i])?) << 18) | (u32::from(val(cleaned[i + 1])?) << 12);
        out.push((n >> 16) as u8);
    } else if rest == 3 {
        let n = (u32::from(val(cleaned[i])?) << 18)
            | (u32::from(val(cleaned[i + 1])?) << 12)
            | (u32::from(val(cleaned[i + 2])?) << 6);
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_does_not_call_the_network() {
        let saved_xai = std::env::var("XAI_API_KEY").ok();
        let saved_grok = std::env::var("GROK_API_KEY").ok();
        std::env::remove_var("XAI_API_KEY");
        std::env::remove_var("GROK_API_KEY");
        let err = HttpProvider {
            remote: Remote::Grok,
        }
        .generate("yard", 32, 1)
        .unwrap_err();
        assert!(err.message.contains("missing API key"));
        assert!(err.message.contains("no request was sent"));
        if let Some(v) = saved_xai {
            std::env::set_var("XAI_API_KEY", v);
        }
        if let Some(v) = saved_grok {
            std::env::set_var("GROK_API_KEY", v);
        }
    }
}
