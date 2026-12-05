//! A JSON art bible. One palette so a set of materials reads as one game.

use crate::derive::{NormalConvention, TileMode};
use serde::Deserialize;

pub const STYLE_SCHEMA: &str = "aether.artbible.v1";

#[derive(Clone, Debug, PartialEq)]
pub struct StyleProfile {
    pub name: String,
    pub palette: Vec<[u8; 3]>,
    pub roughness: [f32; 2],
    pub metallic: Option<f32>,
    pub normal_strength: f32,
    pub max_deviation: f32,
    pub tile: TileMode,
    pub convention: Option<NormalConvention>,
}

#[derive(Deserialize)]
struct RawStyle {
    #[serde(default)]
    name: String,
    #[serde(default)]
    palette: Vec<[u8; 3]>,
    roughness: Option<[f32; 2]>,
    metallic: Option<f32>,
    normal_strength: Option<f32>,
    max_deviation: Option<f32>,
    tile: Option<String>,
    normal_convention: Option<String>,
}

impl StyleProfile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: RawStyle =
            serde_json::from_str(text).map_err(|err| format!("style json: {err}"))?;
        let roughness = raw.roughness.unwrap_or([0.35, 0.9]);
        if !(0.0..=1.0).contains(&roughness[0])
            || !(0.0..=1.0).contains(&roughness[1])
            || roughness[1] + 1e-4 < roughness[0]
        {
            return Err("style roughness must be two values in 0..=1, min then max".into());
        }
        if let Some(m) = raw.metallic {
            if !m.is_finite() || !(0.0..=1.0).contains(&m) {
                return Err("style metallic must be a number in 0..=1".into());
            }
        }
        let normal_strength = raw.normal_strength.unwrap_or(4.0);
        if !normal_strength.is_finite() || normal_strength <= 0.0 {
            return Err("style normal_strength must be a positive number".into());
        }
        let tile = match raw.tile.as_deref() {
            None => TileMode::Offset,
            Some(text) => TileMode::parse(text)
                .ok_or_else(|| format!("style tile must be offset or hist, got {text}"))?,
        };
        let convention = match raw.normal_convention.as_deref() {
            None => None,
            Some(text) => Some(NormalConvention::parse(text).ok_or_else(|| {
                format!("style normal_convention must be opengl or directx, got {text}")
            })?),
        };
        let max_deviation = raw.max_deviation.unwrap_or(0.2);
        if !max_deviation.is_finite() || !(0.0..=1.0).contains(&max_deviation) {
            return Err("style max_deviation must be in 0..=1".into());
        }
        Ok(Self {
            name: if raw.name.is_empty() {
                "style".into()
            } else {
                raw.name
            },
            palette: raw.palette,
            roughness,
            metallic: raw.metallic,
            normal_strength,
            max_deviation,
            tile,
            convention,
        })
    }
}
