//! Turn a prompt or a concept image into a PBR material the asset pipeline can import.
//!
//! Albedo is de-lit and tiled, then height, normals, AO, roughness, and metal are
//! derived from it. Sidecars go through [`aether_core::import_preset`] and
//! [`aether_core::asset_meta`]. The wire document is [`SCHEMA`].

mod author;
mod derive;
mod image;
mod provider;
mod style;

#[cfg(feature = "http")]
mod http;

pub mod cli;

pub use author::{write_material, Written};
pub use derive::{NormalConvention, TileMode};
pub use image::{decode_image, RgbaImage};
pub use provider::{ImageProvider, ProceduralProvider};
pub use style::{StyleProfile, STYLE_SCHEMA};

use aether_diag::codes::{self, CodeInfo};
use aether_diag::Diagnostic;
use author::content_hash;
use derive::{
    ao_from_height, clamp_dim, delight, fit_mean, gray_image, height_from_albedo, make_tileable,
    map_palette, mip_levels, normal_from_height, pack_orm, palette_deviation, seam_error,
    size_from_density,
};
use image::resize;
use provider::ProceduralProvider as Procedural;

/// JSON schema for `aether-artgen --json`.
pub const SCHEMA: &str = "aether.artgen.v1";

/// Seam error at or above this is [`codes::ART_TILE`].
pub const TILE_WARN: f32 = 0.04;

/// A coded failure. Exit 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtError {
    pub code: &'static CodeInfo,
    pub message: String,
}

impl ArtError {
    pub fn source(message: impl Into<String>) -> Self {
        Self {
            code: &codes::ART_SOURCE,
            message: message.into(),
        }
    }

    pub fn style(message: impl Into<String>) -> Self {
        Self {
            code: &codes::ART_STYLE,
            message: message.into(),
        }
    }

    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic::new(self.code, self.message.clone())
    }
}

impl std::fmt::Display for ArtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.code, self.message)
    }
}

impl std::error::Error for ArtError {}

/// What [`generate`] needs. `image` wins over `prompt` when both are set.
#[derive(Clone, Debug)]
pub struct GenerateRequest {
    pub prompt: String,
    pub image: Option<RgbaImage>,
    pub name: String,
    pub size: Option<u32>,
    pub world_meters: f32,
    pub px_per_meter: f32,
    pub seed: u64,
    pub style: Option<StyleProfile>,
    pub convention: Option<NormalConvention>,
    pub provider: String,
    pub metallic: Option<f32>,
    pub roughness: Option<[f32; 2]>,
    pub normal_strength: Option<f32>,
    pub delight: bool,
}

impl Default for GenerateRequest {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            image: None,
            name: "Material".into(),
            size: None,
            world_meters: 1.0,
            px_per_meter: 512.0,
            seed: 1,
            style: None,
            convention: None,
            provider: "procedural".into(),
            metallic: None,
            roughness: None,
            normal_strength: None,
            delight: true,
        }
    }
}

/// Derived maps plus the scores the CLI prints.
#[derive(Clone, Debug)]
pub struct GeneratedMaterial {
    pub stem: String,
    pub width: u32,
    pub height: u32,
    pub albedo: RgbaImage,
    pub normal: RgbaImage,
    pub orm: RgbaImage,
    pub height_map: RgbaImage,
    pub convention: NormalConvention,
    pub tile_score: f32,
    pub palette_before: Option<f32>,
    pub palette_after: Option<f32>,
    pub texel_density: f32,
    pub world_meters: f32,
    pub hash: String,
    pub diagnostics: Vec<Diagnostic>,
    pub provider: String,
    pub seed: u64,
    pub mip_levels: u32,
}

/// Build the maps in memory. Does not touch the disk or the network unless `provider` is remote.
pub fn generate(req: &GenerateRequest) -> Result<GeneratedMaterial, ArtError> {
    let stem = sanitize_stem(&req.name);
    let (mut albedo, provider) = source_image(req)?;
    let (width, height) = target_size(req, albedo.width, albedo.height);
    if albedo.width != width || albedo.height != height {
        albedo = resize(&albedo, width, height);
    }
    let mut diagnostics = Vec::new();
    if req.delight {
        delight(&mut albedo);
        diagnostics.push(
            Diagnostic::new(
                &codes::ART_DELIGHT,
                "removed low-frequency luminance from the albedo",
            )
            .with_span("albedo"),
        );
    }
    let style = req.style.as_ref();
    let mut palette_before = None;
    let mut palette_after = None;
    if let Some(style) = style {
        if !style.palette.is_empty() {
            let before = palette_deviation(&albedo, &style.palette);
            palette_before = Some(before);
            map_palette(&mut albedo, &style.palette);
            let after = palette_deviation(&albedo, &style.palette);
            palette_after = Some(after);
            if before > style.max_deviation {
                diagnostics.push(
                    Diagnostic::new(
                        &codes::ART_PALETTE,
                        format!(
                            "palette deviation {before:.3} is above {:.3}; mapped to {}",
                            style.max_deviation, style.name
                        ),
                    )
                    .with_span("albedo"),
                );
            }
        }
    }
    fit_mean(&mut albedo, 60.0, 200.0);
    let tile = style.map(|s| s.tile).unwrap_or(TileMode::Offset);
    make_tileable(&mut albedo, tile);
    let tile_score = seam_error(&albedo);
    if tile_score >= TILE_WARN {
        diagnostics.push(
            Diagnostic::new(
                &codes::ART_TILE,
                format!("albedo seam error {tile_score:.3} is at or above {TILE_WARN}"),
            )
            .with_span("albedo"),
        );
    }
    let convention = req
        .convention
        .or_else(|| style.and_then(|s| s.convention))
        .unwrap_or(NormalConvention::OpenGl);
    let strength = req
        .normal_strength
        .or_else(|| style.map(|s| s.normal_strength))
        .unwrap_or(4.0);
    let roughness = req
        .roughness
        .or_else(|| style.map(|s| s.roughness))
        .unwrap_or([0.35, 0.9]);
    let metallic = req.metallic.or_else(|| style.and_then(|s| s.metallic));
    let height_f = height_from_albedo(&albedo);
    let normal = normal_from_height(&height_f, width, height, strength, convention, true);
    let ao = ao_from_height(&height_f, width, height);
    let orm = pack_orm(&albedo, &ao, roughness, metallic, req.seed);
    let height_map = gray_image(width, height, &height_f);
    let metal_note = if metallic.is_some() {
        "metalness override applied; roughness estimated from albedo detail"
    } else {
        "roughness and metalness estimated from albedo detail"
    };
    diagnostics.push(Diagnostic::new(&codes::ART_ESTIMATE, metal_note).with_span("orm"));
    let hash = content_hash(&[&albedo.rgba, &normal.rgba, &orm.rgba, &height_map.rgba]);
    Ok(GeneratedMaterial {
        stem,
        width,
        height,
        albedo,
        normal,
        orm,
        height_map,
        convention,
        tile_score,
        palette_before,
        palette_after,
        texel_density: width as f32 / req.world_meters.max(0.01),
        world_meters: req.world_meters,
        hash,
        diagnostics,
        provider,
        seed: req.seed,
        mip_levels: mip_levels(width, height),
    })
}

fn source_image(req: &GenerateRequest) -> Result<(RgbaImage, String), ArtError> {
    if let Some(image) = &req.image {
        return Ok((image.clone(), "file".into()));
    }
    let size = req
        .size
        .unwrap_or_else(|| size_from_density(req.px_per_meter, req.world_meters));
    let size = clamp_dim(size);
    let name = req.provider.to_ascii_lowercase();
    match name.as_str() {
        "" | "procedural" => {
            let img = Procedural.generate(&req.prompt, size, req.seed)?;
            Ok((img, "procedural".into()))
        }
        "grok" | "gemini" => remote_image(&name, &req.prompt, size, req.seed),
        other => Err(ArtError::source(format!("unknown provider {other}"))),
    }
}

#[cfg(feature = "http")]
fn remote_image(
    name: &str,
    prompt: &str,
    size: u32,
    seed: u64,
) -> Result<(RgbaImage, String), ArtError> {
    let remote = if name == "grok" {
        http::Remote::Grok
    } else {
        http::Remote::Gemini
    };
    let img = http::HttpProvider { remote }.generate(prompt, size, seed)?;
    Ok((img, name.into()))
}

#[cfg(not(feature = "http"))]
fn remote_image(
    name: &str,
    _prompt: &str,
    _size: u32,
    _seed: u64,
) -> Result<(RgbaImage, String), ArtError> {
    Err(ArtError::source(format!(
        "provider {name} needs the http cargo feature, which is off"
    )))
}

fn target_size(req: &GenerateRequest, src_w: u32, src_h: u32) -> (u32, u32) {
    if let Some(size) = req.size {
        let size = clamp_dim(size);
        return (size, size);
    }
    if req.image.is_some() {
        return (clamp_dim(src_w), clamp_dim(src_h));
    }
    let size = clamp_dim(size_from_density(req.px_per_meter, req.world_meters));
    (size, size)
}

pub fn sanitize_stem(name: &str) -> String {
    let mut s: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    for prefix in ["T_", "M_", "SM_", "SK_", "VO_", "A_"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            if rest.chars().any(|c| c.is_ascii_alphanumeric()) {
                s = rest.to_string();
                break;
            }
        }
    }
    if s.is_empty() {
        s = "Material".into();
    }
    s
}
