//! Write the material, the maps, and `.aether.meta` through the existing preset API.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use aether_core::asset_meta::{
    AiProvenance, AssetId, AssetMeta, AssetRegistry, ASSET_META_SCHEMA_VERSION,
};
use aether_core::import_preset::{builtin_preset, merge_caller_settings, setting_values};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::derive::mip_levels;
use crate::image::{encode_png, encode_ppm, RgbaImage};
use crate::GeneratedMaterial;

pub struct Written {
    pub material: String,
    pub albedo: String,
    pub normal: String,
    pub orm: String,
    pub height: String,
}

pub fn write_material(
    dir: &Path,
    mat: &GeneratedMaterial,
    prompt: &str,
) -> Result<Written, String> {
    fs::create_dir_all(dir).map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    let stem = &mat.stem;
    let albedo = format!("T_{stem}");
    let normal = format!("T_{stem}_N");
    let orm = format!("T_{stem}_ORM");
    let height = format!("T_{stem}_H");
    let material = format!("M_{stem}");

    let out = TexOut { dir, mat, prompt };
    out.write(&albedo, &mat.albedo, "albedo", true, "ui_texture")?;
    out.write(&normal, &mat.normal, "normal", false, "normal_map")?;
    out.write(&orm, &mat.orm, "orm", false, "texture")?;
    out.write(&height, &mat.height_map, "height", false, "texture")?;

    let mtl = format!(
        "newmtl {material}\nKa 1 1 1\nKd 1 1 1\nKs 0 0 0\nmap_Ka {albedo}.png\nmap_Kd {albedo}.ppm\nnorm {normal}.ppm\nbump {normal}.png\nmap_ORM {orm}.ppm\nmap_Pr {orm}.png\nmap_Bump {height}.ppm\n",
    );
    let mtl_path = dir.join(format!("{material}.mtl"));
    fs::write(&mtl_path, &mtl).map_err(|err| format!("write {}: {err}", mtl_path.display()))?;
    write_meta(
        &mtl_path,
        &mtl.into_bytes(),
        "material",
        &material_settings(),
        "material",
        mat,
        prompt,
    )?;

    let doc = material_doc(mat, &albedo, &normal, &orm, &height, &material);
    let doc_path = dir.join(format!("{material}.artgen.json"));
    fs::write(&doc_path, doc).map_err(|err| format!("write {}: {err}", doc_path.display()))?;

    Ok(Written {
        material: format!("{material}.mtl"),
        albedo: format!("{albedo}.ppm"),
        normal: format!("{normal}.ppm"),
        orm: format!("{orm}.ppm"),
        height: format!("{height}.ppm"),
    })
}

struct TexOut<'a> {
    dir: &'a Path,
    mat: &'a GeneratedMaterial,
    prompt: &'a str,
}

impl TexOut<'_> {
    fn write(
        &self,
        stem: &str,
        img: &RgbaImage,
        role: &str,
        srgb: bool,
        preset: &str,
    ) -> Result<(), String> {
        let png = encode_png(img)?;
        let ppm = encode_ppm(img);
        let png_path = self.dir.join(format!("{stem}.png"));
        let ppm_path = self.dir.join(format!("{stem}.ppm"));
        fs::write(&png_path, &png).map_err(|err| format!("write {}: {err}", png_path.display()))?;
        fs::write(&ppm_path, &ppm).map_err(|err| format!("write {}: {err}", ppm_path.display()))?;
        let settings = texture_settings(preset, role, srgb, self.mat);
        write_meta(
            &png_path,
            &png,
            "texture",
            &settings,
            role,
            self.mat,
            self.prompt,
        )?;
        write_meta(
            &ppm_path,
            &ppm,
            "texture",
            &settings,
            role,
            self.mat,
            self.prompt,
        )?;
        Ok(())
    }
}

fn texture_settings(
    preset: &str,
    role: &str,
    srgb: bool,
    mat: &GeneratedMaterial,
) -> BTreeMap<String, Value> {
    let mut settings = builtin_preset(preset).expect("built-in preset");
    settings.tex_max_px = mat.width.max(mat.height).clamp(1, 16384);
    settings.srgb = Some(srgb);
    if role == "normal" {
        settings.flip_green = mat.convention.flip_green();
        settings.channel_convention = mat.convention.channel_convention().into();
    }
    let mut map = setting_values(&settings);
    map.insert(
        "color_space".into(),
        Value::from(if srgb { "srgb" } else { "linear" }),
    );
    map.insert("channel_role".into(), Value::from(role));
    map.insert(
        "mip_levels".into(),
        json!(mip_levels(mat.width, mat.height)),
    );
    map.insert("mip_filter".into(), Value::from("box"));
    map.insert("texel_density".into(), json!(round6(mat.texel_density)));
    map
}

fn material_settings() -> BTreeMap<String, Value> {
    let settings = builtin_preset("material").expect("material preset");
    setting_values(&settings)
}

fn write_meta(
    path: &Path,
    bytes: &[u8],
    kind: &str,
    settings: &BTreeMap<String, Value>,
    role: &str,
    mat: &GeneratedMaterial,
    prompt: &str,
) -> Result<(), String> {
    let rel = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(role)
        .to_string();
    let mut meta = AssetMeta {
        schema_version: ASSET_META_SCHEMA_VERSION,
        asset_id: AssetId::deterministic_from_path(&format!("{}/{}", mat.stem, rel)),
        kind: kind.into(),
        source_hash: AssetRegistry::compute_source_hash(bytes),
        import_settings: BTreeMap::new(),
        ai_provenance: Some(provenance(mat, prompt)),
    };
    merge_caller_settings(&mut meta, settings);
    let sidecar = AssetRegistry::sidecar_path(path);
    AssetRegistry::write_meta_file(&sidecar, &meta)
}

fn provenance(mat: &GeneratedMaterial, prompt: &str) -> AiProvenance {
    let procedural = mat.provider == "procedural" || mat.provider == "file";
    AiProvenance {
        origin: if mat.provider == "file" {
            "ai_assisted".into()
        } else if procedural {
            "procedural".into()
        } else {
            "ai_generated".into()
        },
        ai_generated: if procedural { None } else { Some(true) },
        provider: Some(mat.provider.clone()),
        generator: Some("aether-artgen".into()),
        model: Some(mat.provider.clone()),
        prompt_hash: Some(hex_sha(prompt.as_bytes())),
        human_authored_ratio: Some(0.0),
        human_edits: Vec::new(),
        disclose_steam: Some(!procedural),
        notes: None,
        extra: BTreeMap::new(),
    }
}

fn material_doc(
    mat: &GeneratedMaterial,
    albedo: &str,
    normal: &str,
    orm: &str,
    height: &str,
    material: &str,
) -> String {
    let levels = mip_levels(mat.width, mat.height);
    let mip = |srgb: bool| {
        json!({
            "filter": "box",
            "levels": levels,
            "srgb": srgb,
        })
    };
    let doc = json!({
        "convention": mat.convention.as_str(),
        "hash": mat.hash,
        "maps": {
            "albedo": format!("{albedo}.png"),
            "height": format!("{height}.png"),
            "normal": format!("{normal}.png"),
            "orm": format!("{orm}.png"),
        },
        "mip": {
            "albedo": mip(true),
            "height": mip(false),
            "normal": mip(false),
            "orm": mip(false),
        },
        "name": material,
        "orm": { "a": "one", "b": "metallic", "g": "roughness", "r": "ao" },
        "schema": "aether.material.v1",
        "shading": "metallic_roughness",
        "texel_density": {
            "px_per_meter": round6(mat.texel_density),
            "world_meters": round6(mat.world_meters),
        },
    });
    let mut text = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    text
}

fn hex_sha(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    hex32(&digest)
}

pub fn content_hash(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((*part).len().to_le_bytes());
        hasher.update(part);
    }
    hex32(&hasher.finalize().into())
}

fn hex32(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

fn round6(v: f32) -> f64 {
    (f64::from(v) * 1_000_000.0).round() / 1_000_000.0
}
