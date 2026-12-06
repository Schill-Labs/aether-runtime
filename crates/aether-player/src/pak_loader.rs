use crate::cli::TitleKey;
use aether_core::world_doc::{EntityId, MaterialGraphDef, MeshRef, Transform, UnifiedEntity, UnifiedScene};
use aether_pak::{Pak, PakStack};
use aether_render::tex_codec::{decode_cooked_texture, TexFormat};
use aether_render::{
    decode_bc6h_ufloat, ApakReader, PrecompiledShaderBundle, ShaderBytecodeKind,
    APAK_ENCRYPTED_VERSION, APAK_MAGIC, APAK_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CookedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CookedMeshRecord {
    pub name: String,
    pub vertices: Vec<CookedVertex>,
    pub indices: Vec<u32>,
    pub texcoords: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub emission: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct CookedTextureData {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// RGBA8 pixels; empty when `compressed` holds the cooked blocks.
    pub rgba: Vec<u8>,
    pub srgb: bool,
    /// Cooked block data (all mips), uploaded to the GPU without expansion when supported.
    pub compressed: Option<std::sync::Arc<aether_render::compressed_tex::CompressedTexture>>,
}

#[derive(Clone, Debug)]
pub struct CookedHdrEnv {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct LoadedPak {
    pub encrypted: bool,
    pub version: u32,
    pub entry_count: usize,
    pub scene: UnifiedScene,
    pub shader_bundle: Option<PrecompiledShaderBundle>,
    pub meshes: Vec<CookedMeshRecord>,
    pub textures: Vec<CookedTextureData>,
    pub hdr_env: Option<CookedHdrEnv>,
    pub manifest: Option<Value>,
    /// Raw `anim/` entries (authored glTF models and animation graphs) by entry name.
    pub anim_assets: BTreeMap<String, Vec<u8>>,
    /// Cooked `audio/*` entries (encoded WAV/FLAC/Ogg/Opus clips and an optional
    /// `audio/project.json`) as `(entry_name, bytes)`; the audio runtime imports them by name.
    pub audio: Vec<(String, Vec<u8>)>,
}

/// The entries of whatever archive version was opened: a v1/v2 reader or a v3 pak stack
/// (memory-mapped base plus any patch paks mounted over it).
enum Source<'a> {
    Legacy(ApakReader<'a>),
    Stack(PakStack),
}

impl Source<'_> {
    fn get(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, String> {
        match self {
            Self::Legacy(r) => Ok(r.get(name)?.map(Cow::Borrowed)),
            // `verify_all` ran when the archive was opened.
            Self::Stack(s) => s.get_unverified(name),
        }
    }

    fn names(&self) -> Vec<String> {
        match self {
            Self::Legacy(r) => r.names().map(str::to_string).collect(),
            Self::Stack(s) => s.names(),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Legacy(r) => r.len(),
            Self::Stack(s) => s.names().len(),
        }
    }

    fn is_encrypted(&self) -> bool {
        match self {
            Self::Legacy(r) => r.is_encrypted(),
            Self::Stack(s) => s.is_encrypted(),
        }
    }

    fn verify_all(&self) -> Result<(), String> {
        match self {
            Self::Legacy(r) => r.verify_all(),
            Self::Stack(s) => s.verify_all(),
        }
    }

    fn read_shader_bundle(&self) -> Result<Option<PrecompiledShaderBundle>, String> {
        match self.get("shaders/precompiled.bundle")? {
            Some(bytes) => PrecompiledShaderBundle::decode(&bytes).map(Some),
            None => Ok(None),
        }
    }
}

/// Patch paks sitting beside `pak`, named `<stem>.patch<N>.apak`, in ascending N. They mount in
/// that order, each over the one before.
pub fn discover_patches(pak: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (pak.parent(), pak.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    let prefix = format!("{stem}.patch");
    let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let n = name.strip_prefix(&prefix)?.strip_suffix(".apak")?.parse::<u32>().ok()?;
            Some((n, e.path()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

pub fn load_pak_from_path(path: &Path, title_key: Option<&TitleKey>) -> Result<LoadedPak, String> {
    load_pak_with_patches(path, &discover_patches(path), title_key)
}

/// Load a pak and mount patch paks over it, in order. Patches need an APAK v3 base.
pub fn load_pak_with_patches(
    path: &Path,
    patches: &[PathBuf],
    title_key: Option<&TitleKey>,
) -> Result<LoadedPak, String> {
    let mut head = [0u8; 8];
    {
        use std::io::Read;
        let mut f = std::fs::File::open(path)
            .map_err(|e| format!("failed to open .apak archive '{}': {e}", path.display()))?;
        f.read_exact(&mut head)
            .map_err(|_| "invalid .apak archive: file shorter than 16-byte header".to_string())?;
    }
    if Pak::is_v3(&head) {
        let key = title_key.map(|k| *k.as_bytes());
        let mut stack = PakStack::new(Pak::open(path, key.as_ref())?)?;
        for p in patches {
            stack.mount(Pak::open(p, key.as_ref())?)?;
        }
        return load_from_source(Source::Stack(stack), 3);
    }
    if !patches.is_empty() {
        return Err("patch paks need an APAK v3 base archive (recook with aether-cook)".to_string());
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("failed to read .apak archive '{}': {e}", path.display()))?;
    load_pak_from_bytes(&bytes, title_key)
}

pub fn load_pak_from_bytes(bytes: &[u8], title_key: Option<&TitleKey>) -> Result<LoadedPak, String> {
    if bytes.len() < 16 {
        return Err("invalid .apak archive: file shorter than 16-byte header".to_string());
    }
    if &bytes[0..4] != APAK_MAGIC {
        return Err("invalid .apak archive: bad magic header".to_string());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let reader = match version {
        3 => {
            let key = title_key.map(|k| *k.as_bytes());
            let stack = PakStack::new(Pak::from_bytes(bytes.to_vec(), key.as_ref())?)?;
            return load_from_source(Source::Stack(stack), 3);
        }
        APAK_ENCRYPTED_VERSION => {
            let key = title_key.ok_or_else(|| {
                "encrypted .apak v2 archive requires a decryption key (--key-hex or --key-env)"
                    .to_string()
            })?;
            ApakReader::open_encrypted(bytes, key.as_bytes())?
        }
        APAK_VERSION => ApakReader::open(bytes)?,
        other => {
            return Err(format!("unsupported .apak archive version {other}"));
        }
    };
    load_from_source(Source::Legacy(reader), version)
}

fn load_from_source(reader: Source<'_>, version: u32) -> Result<LoadedPak, String> {
    reader.verify_all()?;

    let manifest = match reader.get("manifest.json")? {
        Some(raw) => Some(
            serde_json::from_slice::<Value>(&raw)
                .map_err(|e| format!("invalid manifest.json inside .apak: {e}"))?,
        ),
        None => None,
    };

    let shader_bundle = reader.read_shader_bundle()?;
    if let Some(bundle) = &shader_bundle {
        validate_shader_bundle(bundle)?;
    }

    let mut scene = if let Some(aether_bytes) = reader.get("scene.aether")? {
        let text = std::str::from_utf8(&aether_bytes)
            .map_err(|e| format!("invalid UTF-8 in scene.aether: {e}"))?;
        UnifiedScene::from_aether_text(text)
            .map_err(|e| format!("failed to parse scene.aether: {e}"))?
    } else {
        load_fallback_scene_from_v1(&reader)?
    };
    scene.propagate_transforms();

    let default_tex_dim = manifest
        .as_ref()
        .and_then(|m| m.get("tex_dim"))
        .and_then(Value::as_u64)
        .map(|v| v as u32);

    let cook_manifest = match reader.get("cook_manifest.json")? {
        Some(raw) => serde_json::from_slice::<Value>(&raw).ok(),
        None => None,
    };
    let mut textures = Vec::new();
    let mut names: Vec<String> = reader.names();
    names.sort();
    for name in &names {
        let Some(ext) = name.strip_prefix("textures/").and_then(|n| n.rsplit_once('.')).map(|(_, e)| e) else {
            continue;
        };
        let Some(fmt) = TexFormat::from_ext(ext) else { continue };
        let Some(bytes) = reader.get(name)? else { continue };
        // Cooked entries (aether-cook) are mip blobs of any block format; raw single-level BC7
        // (editor and test packs) is the legacy form.
        let report = cook_manifest
            .as_ref()
            .and_then(|m| m.get("textures"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|t| t.get("entry").and_then(Value::as_str) == Some(name.as_str())));
        let extent = report
            .and_then(|t| Some((t.get("width")?.as_u64()? as u32, t.get("height")?.as_u64()? as u32)))
            .filter(|_| decode_cooked_texture(fmt, &bytes, None).is_some());
        if let Some((w, h, rgba)) = decode_cooked_texture(fmt, &bytes, extent) {
            let srgb = match report.and_then(|t| t.get("srgb")).and_then(Value::as_bool) {
                Some(s) => s,
                None => !fmt.is_normal() && (name.contains("albedo") || name.contains("base_color")),
            };
            // Keep the blocks (all mips) and skip the RGBA expansion when the header size is the
            // true size; the renderer uploads them directly or decodes as its fallback.
            let compressed = aether_render::compressed_tex::CompressedTexture::from_blob(fmt, &bytes)
                .filter(|c| (c.width(), c.height()) == (w, h))
                .map(std::sync::Arc::new);
            let rgba = if compressed.is_some() { Vec::new() } else { rgba };
            textures.push(CookedTextureData { name: name.clone(), width: w, height: h, rgba, srgb, compressed });
        } else if fmt == TexFormat::Bc7 {
            let (w, h) = resolve_bc7_dims(name, bytes.len(), manifest.as_ref(), default_tex_dim)?;
            let rgba = aether_render::tex_codec::bc7::decode_bc7(w, h, &bytes);
            let srgb = name.contains("albedo") || name.contains("base_color");
            textures.push(CookedTextureData { name: name.clone(), width: w, height: h, rgba, srgb, compressed: None });
        } else {
            return Err(format!("texture '{name}' is not a valid {ext} mip blob"));
        }
    }

    let hdr_env = if let Some(bc6h_entry) = names
        .iter()
        .find(|n| n.starts_with("textures/") && n.ends_with(".bc6h"))
    {
        if let Some(bc6h_bytes) = reader.get(bc6h_entry)? {
            let (w, h) = resolve_bc6h_dims(bc6h_bytes.len(), manifest.as_ref())?;
            let flat = decode_bc6h_ufloat(w, h, &bc6h_bytes);
            let mut rgb = Vec::with_capacity((w as usize) * (h as usize));
            for px in flat.as_chunks::<3>().0 {
                rgb.push([
                    px[0].clamp(0.0, 65000.0),
                    px[1].clamp(0.0, 65000.0),
                    px[2].clamp(0.0, 65000.0),
                ]);
            }
            Some(CookedHdrEnv {
                width: w,
                height: h,
                rgb,
            })
        } else {
            None
        }
    } else {
        None
    };

    let meshes = if let Some(mesh_bytes) = reader.get("meshes/scene_meshes.json")? {
        serde_json::from_slice::<Vec<CookedMeshRecord>>(&mesh_bytes)
            .map_err(|e| format!("failed to parse meshes/scene_meshes.json: {e}"))?
    } else {
        Vec::new()
    };

    let mut anim_assets = BTreeMap::new();
    for name in &names {
        if name.starts_with("anim/") {
            if let Some(bytes) = reader.get(name)? {
                anim_assets.insert(name.clone(), bytes.to_vec());
            }
        }
    }
    let mut audio = Vec::new();
    for name in names.iter().filter(|n| n.starts_with("audio/")) {
        if let Some(bytes) = reader.get(name)? {
            audio.push((name.clone(), bytes.to_vec()));
        }
    }

    Ok(LoadedPak {
        encrypted: reader.is_encrypted(),
        version,
        entry_count: reader.len(),
        scene,
        shader_bundle,
        meshes,
        textures,
        hdr_env,
        manifest,
        anim_assets,
        audio,
    })
}

fn validate_shader_bundle(bundle: &PrecompiledShaderBundle) -> Result<(), String> {
    if bundle.entries.is_empty() {
        return Err("precompiled shader bundle contains no shader entries".to_string());
    }
    for entry in &bundle.entries {
        match entry.kind {
            ShaderBytecodeKind::Wgsl => {
                std::str::from_utf8(&entry.bytecode).map_err(|e| {
                    format!("shader '{}' WGSL entry is invalid UTF-8: {e}", entry.name)
                })?;
            }
            ShaderBytecodeKind::SpirV => {
                let _words = PrecompiledShaderBundle::spirv_words(entry)?;
            }
            ShaderBytecodeKind::Dxil => {
                if entry.bytecode.len() < 8 || &entry.bytecode[0..4] != b"DXBC" {
                    return Err(format!(
                        "shader '{}' DXIL entry missing DXBC header",
                        entry.name
                    ));
                }
            }
        }
    }
    Ok(())
}

fn resolve_bc7_dims(
    name: &str,
    byte_len: usize,
    manifest: Option<&Value>,
    default_dim: Option<u32>,
) -> Result<(u32, u32), String> {
    if let Some(arr) = manifest
        .and_then(|m| m.get("texture_extents"))
        .and_then(|m| m.get(name))
        .and_then(Value::as_array)
    {
        if arr.len() == 2 {
            if let (Some(w), Some(h)) = (arr[0].as_u64(), arr[1].as_u64()) {
                let (w, h) = (w as u32, h as u32);
                let expected = ((w / 4) as usize) * ((h / 4) as usize) * 16;
                if w >= 4 && h >= 4 && expected == byte_len {
                    return Ok((w, h));
                }
            }
        }
    }
    if let Some(dim) = default_dim {
        let blocks = ((dim.max(4) / 4) as usize) * ((dim.max(4) / 4) as usize);
        if blocks * 16 == byte_len {
            return Ok((dim, dim));
        }
    }
    if byte_len == 0 || !byte_len.is_multiple_of(16) {
        return Err(format!("invalid BC7 byte size {byte_len} for '{name}'"));
    }
    let blocks = byte_len / 16;
    let side = (blocks as f64).sqrt().round() as usize;
    if side * side == blocks && side > 0 {
        let dim = (side as u32) * 4;
        return Ok((dim, dim));
    }
    Err(format!(
        "cannot infer BC7 dimensions from {byte_len} bytes for '{name}'"
    ))
}

fn resolve_bc6h_dims(byte_len: usize, manifest: Option<&Value>) -> Result<(u32, u32), String> {
    if let Some(arr) = manifest
        .and_then(|m| m.get("env_extent"))
        .and_then(Value::as_array)
    {
        if arr.len() == 2 {
            if let (Some(w), Some(h)) = (arr[0].as_u64(), arr[1].as_u64()) {
                let (w, h) = (w as u32, h as u32);
                let expected = ((w / 4) as usize) * ((h / 4) as usize) * 16;
                if w >= 4 && h >= 4 && expected == byte_len {
                    return Ok((w, h));
                }
            }
        }
    }
    if byte_len == 0 || !byte_len.is_multiple_of(16) {
        return Err(format!("invalid BC6H byte size {byte_len}"));
    }
    let blocks = byte_len / 16;
    // Try 2:1 equirectangular first (w = 2*h => blocks = 2 * bh^2)
    let bh = ((blocks / 2) as f64).sqrt().round() as usize;
    if 2 * bh * bh == blocks && bh > 0 {
        return Ok(((bh as u32) * 8, (bh as u32) * 4));
    }
    let side = (blocks as f64).sqrt().round() as usize;
    if side * side == blocks && side > 0 {
        let dim = (side as u32) * 4;
        return Ok((dim, dim));
    }
    Ok(((blocks as u32) * 4, 4))
}

fn load_fallback_scene_from_v1(reader: &Source<'_>) -> Result<UnifiedScene, String> {
    let mut scene = UnifiedScene::new("PackagedScene");
    let mut mat_id_by_preset: BTreeMap<String, _> = BTreeMap::new();

    if let Some(sg_bytes) = reader.get("scene_graph.json")? {
        if let Ok(sg_val) = serde_json::from_slice::<Value>(&sg_bytes) {
            if let Some(nodes) = sg_val.get("nodes").and_then(Value::as_array) {
                for (idx, n) in nodes.iter().enumerate() {
                    let raw_id = n.get("id").and_then(Value::as_u64).unwrap_or((idx + 1) as u64);
                    let name = n
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Entity")
                        .to_string();
                    let preset = n
                        .get("material_preset")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .to_string();
                    let mid = if let Some(&existing) = mat_id_by_preset.get(&preset) {
                        existing
                    } else {
                        let m = scene.alloc_material(preset.clone());
                        mat_id_by_preset.insert(preset, m);
                        m
                    };
                    let pos = read_vec3(n.get("local_pos")).unwrap_or([0.0, 0.0, 0.0]);
                    let scale = read_vec3(n.get("local_scale")).unwrap_or([1.0, 1.0, 1.0]);
                    let eid = EntityId(raw_id.max(1));
                    let mut ent = UnifiedEntity::new(eid, name.clone());
                    ent.parent = n.get("parent").and_then(Value::as_u64).map(EntityId);
                    ent.visible = n.get("visible").and_then(Value::as_bool).unwrap_or(true);
                    ent.transform = Transform {
                        translation: pos,
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        scale,
                    };
                    ent.material = Some(mid);
                    if eid.0 > 1 || nodes.len() == 1 {
                        let mesh_kind = infer_primitive_mesh(&name);
                        ent.mesh = Some(MeshRef {
                            asset_path: mesh_kind,
                            ..Default::default()
                        });
                    }
                    scene.entities.insert(eid, ent);
                }
            }
        }
    }

    if scene.entities.is_empty() {
        if let Some(proj_bytes) = reader.get("project.aether.json")? {
            if let Ok(proj_val) = serde_json::from_slice::<Value>(&proj_bytes) {
                let mat = MaterialGraphDef {
                    name: "DefaultPbr".to_string(),
                    ..Default::default()
                };
                let mid = mat.id;
                scene.materials.insert(mid, mat);

                if let Some(entities) = proj_val
                    .get("world_scene")
                    .and_then(|w| w.get("entities"))
                    .and_then(Value::as_array)
                {
                    for (idx, e) in entities.iter().enumerate() {
                        let eid = EntityId(
                            e.get("id")
                                .and_then(Value::as_u64)
                                .unwrap_or((idx + 1) as u64),
                        );
                        let name = e
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("Entity")
                            .to_string();
                        let pos = read_vec3(e.get("pos")).unwrap_or([0.0, 0.5, 0.0]);
                        let mut ent = UnifiedEntity::new(eid, name.clone());
                        ent.transform.translation = pos;
                        ent.material = Some(mid);
                        ent.mesh = Some(MeshRef {
                            asset_path: infer_primitive_mesh(&name),
                            ..Default::default()
                        });
                        scene.entities.insert(eid, ent);
                    }
                }
            }
        }
    }

    if scene.entities.is_empty() {
        let eid = scene.spawn("DefaultActor");
        if let Some(ent) = scene.entities.get_mut(&eid) {
            ent.transform.translation = [0.0, 0.5, 0.0];
            ent.mesh = Some(MeshRef::default());
        }
    }

    Ok(scene)
}

fn read_vec3(v: Option<&Value>) -> Option<[f32; 3]> {
    let arr = v?.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    Some([
        arr[0].as_f64()? as f32,
        arr[1].as_f64()? as f32,
        arr[2].as_f64()? as f32,
    ])
}

fn infer_primitive_mesh(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.contains("orb") || lower.contains("sphere") {
        "primitive:orb".to_string()
    } else if lower.contains("crystal") {
        "primitive:crystal".to_string()
    } else if lower.contains("tower") {
        "primitive:tower".to_string()
    } else if lower.contains("spire") {
        "primitive:spire".to_string()
    } else if lower.contains("monolith") {
        "primitive:monolith".to_string()
    } else if lower.contains("plane") || lower.contains("floor") || lower.contains("ground") {
        "primitive:plane".to_string()
    } else {
        "primitive:cube".to_string()
    }
}

#[cfg(test)]
mod v3_tests {
    use super::*;
    use aether_pak::{write_patch, PakWriter, WriterOptions};

    fn scratch(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether_player_pak_{label}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn scene_text(name: &str) -> String {
        let mut s = UnifiedScene::new(name);
        s.spawn("Crate");
        s.to_aether_text()
    }

    fn write_pak(path: &Path, scene: &str, key: Option<[u8; 32]>) -> aether_pak::PakSummary {
        let mut w = PakWriter::create(path, WriterOptions { key, ..Default::default() }).unwrap();
        w.add("scene.aether", scene.as_bytes()).unwrap();
        w.add("manifest.json", br#"{"tex_dim":4}"#).unwrap();
        w.finish().unwrap()
    }

    #[test]
    fn loads_a_v3_pak_plain_and_encrypted() {
        let dir = scratch("load");
        let plain = dir.join("g.apak");
        write_pak(&plain, &scene_text("PlainScene"), None);
        let l = load_pak_from_path(&plain, None).unwrap();
        assert_eq!(l.version, 3);
        assert!(!l.encrypted);
        assert_eq!(l.entry_count, 2);
        assert_eq!(l.scene.entities.len(), 1);

        let enc = dir.join("e.apak");
        write_pak(&enc, &scene_text("EncScene"), Some([5; 32]));
        assert!(load_pak_from_path(&enc, None).is_err(), "encrypted pak without a key is refused");
        let key = crate::cli::parse_key_hex(&"05".repeat(32)).unwrap();
        let l = load_pak_from_path(&enc, Some(&key)).unwrap();
        assert!(l.encrypted);
        let wrong = crate::cli::parse_key_hex(&"06".repeat(32)).unwrap();
        assert!(load_pak_from_path(&enc, Some(&wrong)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patch_paks_beside_the_base_mount_in_numeric_order() {
        let dir = scratch("patch");
        let base = dir.join("game.apak");
        let s0 = write_pak(&base, &scene_text("V0"), None);
        let new1 = dir.join("n1.apak");
        {
            let mut w = PakWriter::create(&new1, WriterOptions::default()).unwrap();
            let mut sc = UnifiedScene::new("V1");
            sc.spawn("A");
            sc.spawn("B");
            w.add("scene.aether", sc.to_aether_text().as_bytes()).unwrap();
            w.add("manifest.json", br#"{"tex_dim":4}"#).unwrap();
            w.finish().unwrap();
        }
        let stack = PakStack::new(Pak::open(&base, None).unwrap()).unwrap();
        let p1 = dir.join("game.patch1.apak");
        let (s1, unchanged) =
            write_patch(&stack, &Pak::open(&new1, None).unwrap(), &p1, s0.id, WriterOptions::default()).unwrap();
        assert_eq!(unchanged, 1, "manifest.json is unchanged and stays out of the patch");
        assert_eq!(s1.entries, 1);
        // a stray file must not be picked up
        std::fs::write(dir.join("game.patchX.apak"), b"junk").unwrap();
        std::fs::write(dir.join("other.patch1.apak"), b"junk").unwrap();
        assert_eq!(discover_patches(&base), vec![p1.clone()]);

        let loaded = load_pak_from_path(&base, None).unwrap();
        assert_eq!(loaded.scene.entities.len(), 2, "the patched scene.aether wins over the base");
        // Without the patch next to it the base loads as it was.
        std::fs::remove_file(&p1).unwrap();
        assert_eq!(load_pak_from_path(&base, None).unwrap().scene.entities.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_cooked_mip_blobs_of_every_texture_format_and_rebuilds_normal_z() {
        use aether_render::tex_codec::{encode_level, pack_mip_blob, TexFormat};
        let (w, h) = (24u32, 20u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = (0.5 * (x as f32 / 6.0).sin(), 0.5 * (y as f32 / 5.0).cos());
                let nz = (1.0f32 - nx * nx - ny * ny).sqrt();
                rgba.extend_from_slice(&[((nx * 0.5 + 0.5) * 255.0) as u8, ((ny * 0.5 + 0.5) * 255.0) as u8, ((nz * 0.5 + 0.5) * 255.0) as u8, 255]);
            }
        }
        let dir = scratch("textures");
        let path = dir.join("t.apak");
        let formats = [
            ("textures/n.bc5", TexFormat::Bc5),
            ("textures/a_albedo.bc7", TexFormat::Bc7),
            ("textures/q.astc6x6", TexFormat::Astc { bx: 6, by: 6 }),
            ("textures/qn.astc4x4n", TexFormat::AstcNormal { bx: 4, by: 4 }),
        ];
        let mut wr = PakWriter::create(&path, WriterOptions::default()).unwrap();
        wr.add("scene.aether", scene_text("Tex").as_bytes()).unwrap();
        for (name, fmt) in formats {
            let blob = pack_mip_blob(&[(w, h, Cow::Owned(encode_level(fmt, aether_render::tex_codec::TexQuality::Normal, w, h, &rgba)))]);
            wr.add(name, &blob).unwrap();
        }
        wr.add(
            "cook_manifest.json",
            br#"{"textures":[{"entry":"textures/a_albedo.bc7","width":24,"height":20,"srgb":true},{"entry":"textures/n.bc5","width":24,"height":20,"srgb":false}]}"#,
        )
        .unwrap();
        wr.finish().unwrap();
        let l = load_pak_from_path(&path, None).unwrap();
        assert_eq!(l.textures.len(), 4);
        for t in &l.textures {
            assert_eq!((t.width, t.height), (w, h), "{}", t.name);
            let c = t.compressed.as_ref().expect("cooked blobs stay compressed");
            assert!(t.rgba.is_empty(), "no RGBA expansion at load: {}", t.name);
            assert_eq!(c.decode_rgba().len(), (w * h * 4) as usize);
            assert_eq!(t.srgb, t.name.ends_with("a_albedo.bc7"), "{}", t.name);
        }
        for name in ["textures/n.bc5", "textures/qn.astc4x4n"] {
            let t = l.textures.iter().find(|t| t.name == name).unwrap();
            let decoded = t.compressed.as_ref().unwrap().decode_rgba();
            #[allow(clippy::chunks_exact_to_as_chunks)]
            for (got, want) in decoded.chunks_exact(4).zip(rgba.chunks_exact(4)) {
                assert!((i32::from(got[2]) - i32::from(want[2])).abs() <= 12, "{name}: Z {} vs {}", got[2], want[2]);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_v1_archives_still_load() {
        let mut w = aether_render::ApakWriter::new();
        w.add_entry("scene.aether", scene_text("Legacy").as_bytes());
        let l = load_pak_from_bytes(&w.finish(), None).unwrap();
        assert_eq!(l.version, 1);
        assert_eq!(l.scene.entities.len(), 1);
    }
}
