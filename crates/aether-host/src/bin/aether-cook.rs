//! Standalone CLI asset cooker (`P07`) for Aether Engine.
//!
//! Validates glTF assets, checks ORM linear/sRGB metadata (`--validate-orm`),
//! decodes textures (PNG/JPEG/HDR/TGA/BMP/WebP/EXR/KTX2/BasisU) and audio
//! (WAV/FLAC/OGG/OPUS), generates `meshopt` LOD0-LOD3 chains, pre-filters mipmaps,
//! compresses BC7/BC1 textures, and writes checksum-verified v1 `.apak` bundles.

use aether_core::asset_meta::{AssetId, AssetRegistry, ASSET_META_EXT};
use aether_host::asset_import::{
    decode_audio_file, decode_image_file, import_asset, is_audio_extension, ImportOptions,
};
use aether_render::asset_cook::{
    build_provenance_manifest, is_linear_only_stem, ProvenanceAssetRecord,
};
use aether_render::{
    compress_rgba_to_bc1, compress_rgba_to_bc7_mode6, cook_audio_bytes, cook_mesh_lods,
    generate_mip_chain_rgba8, pack_atlas_into_apak, pack_rgba_atlas, validate_orm_directory,
    validate_orm_meta, ApakReader, ApakWriter, AtlasPackConfig, AtlasSpriteInput, PlatformTarget,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

struct CookCliConfig {
    input: PathBuf,
    output: PathBuf,
    target: String,
    texture_dim: u32,
    lods: Vec<f32>,
    validate_orm: bool,
    provenance: bool,
    strict: bool,
    pack_atlas: Option<String>,
}

fn print_usage() {
    eprintln!(
        "usage: aether-cook --input <file_or_dir> --output <out_dir> [--target <platform>] [--texture-dim <px>] [--lods <1.0,0.75,0.5,0.25>] [--validate-orm] [--provenance] [--strict] [--pack-atlas <name>]"
    );
}

fn parse_args() -> Result<CookCliConfig, i32> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut target = "windows".to_string();
    let mut texture_dim: u32 = 1024;
    let mut lods: Vec<f32> = vec![1.0, 0.75, 0.50, 0.25];
    let mut validate_orm = false;
    let mut provenance = false;
    let mut strict = false;
    let mut pack_atlas: Option<String> = None;

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Err(0);
            }
            "--input" | "-i" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --input requires a path");
                    return Err(2);
                };
                input = Some(PathBuf::from(val));
            }
            "--output" | "-o" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --output requires a directory path");
                    return Err(2);
                };
                output = Some(PathBuf::from(val));
            }
            "--target" | "-t" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --target requires a platform name");
                    return Err(2);
                };
                target = val;
            }
            "--texture-dim" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --texture-dim requires an integer");
                    return Err(2);
                };
                texture_dim = match val.parse::<u32>() {
                    Ok(n) if n >= 4 => n.clamp(4, 4096),
                    _ => {
                        eprintln!("aether-cook error: invalid --texture-dim '{val}'");
                        return Err(2);
                    }
                };
            }
            "--lods" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --lods requires comma-separated ratios");
                    return Err(2);
                };
                let mut parsed = Vec::new();
                for tok in val.split(',') {
                    let t = tok.trim();
                    if t.is_empty() {
                        continue;
                    }
                    match t.parse::<f32>() {
                        Ok(r) if r.is_finite() && r > 0.0 => parsed.push(r.clamp(0.05, 1.0)),
                        _ => {
                            eprintln!("aether-cook error: invalid LOD ratio '{t}'");
                            return Err(2);
                        }
                    }
                }
                if parsed.is_empty() {
                    eprintln!("aether-cook error: --lods must contain at least one ratio");
                    return Err(2);
                }
                lods = parsed;
            }
            "--validate-orm" => {
                validate_orm = true;
            }
            "--provenance" => {
                provenance = true;
            }
            "--strict" => {
                strict = true;
            }
            "--pack-atlas" => {
                let Some(val) = args.next() else {
                    eprintln!("aether-cook error: --pack-atlas requires an atlas name");
                    return Err(2);
                };
                pack_atlas = Some(val);
            }
            other => {
                eprintln!("unknown flag '{other}'");
                print_usage();
                return Err(2);
            }
        }
    }

    let Some(input) = input else {
        eprintln!("aether-cook error: missing required --input <file_or_dir>");
        print_usage();
        return Err(2);
    };
    let Some(output) = output else {
        eprintln!("aether-cook error: missing required --output <out_dir>");
        print_usage();
        return Err(2);
    };

    Ok(CookCliConfig {
        input,
        output,
        target,
        texture_dim,
        lods,
        validate_orm,
        provenance,
        strict,
        pack_atlas,
    })
}

fn is_mesh_ext(ext: &str) -> bool {
    matches!(
        ext,
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "usd" | "usda" | "usdc"
    )
}

fn is_texture_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "webp" | "exr" | "ktx2" | "basis"
    )
}

fn is_aux_authoring_file(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".ink.json")
        || matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("yarn" | "map" | "ldtk" | "tmj" | "tmx" | "aether")
        )
}

fn normalize_prov_key(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    #[cfg(windows)]
    {
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        stripped.replace('\\', "/").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s.into_owned()
    }
}

fn rel_asset_path(input_root: &Path, asset_path: &Path) -> String {
    if input_root.is_dir() {
        if let Ok(rel) = asset_path.strip_prefix(input_root) {
            let s = rel.to_string_lossy().replace('\\', "/");
            if !s.is_empty() {
                return s;
            }
        }
    }
    asset_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.replace('\\', "/"))
        .unwrap_or_else(|| asset_path.display().to_string().replace('\\', "/"))
}

fn collect_provenance_records(
    cfg: &CookCliConfig,
    meshes: &[PathBuf],
    textures: &[PathBuf],
    audios: &[PathBuf],
    aux_files: &[PathBuf],
) -> Result<Vec<ProvenanceAssetRecord>, String> {
    let mut meta_files = Vec::new();
    if cfg.input.is_file() {
        let sidecar = AssetRegistry::sidecar_path(&cfg.input);
        if sidecar.is_file() {
            meta_files.push(sidecar);
        }
    } else if cfg.input.is_dir() {
        let out_norm = normalize_prov_key(&cfg.output);
        let mut stack = vec![cfg.input.clone()];
        while let Some(dir) = stack.pop() {
            let rd = fs::read_dir(&dir)
                .map_err(|e| format!("failed to read dir '{}': {e}", dir.display()))?;
            let mut entries: Vec<PathBuf> = rd.filter_map(|r| r.ok().map(|e| e.path())).collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    if normalize_prov_key(&p) != out_norm {
                        stack.push(p);
                    }
                } else if p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with(ASSET_META_EXT))
                {
                    meta_files.push(p);
                }
            }
        }
    }
    meta_files.sort();

    let mut sidecar_records: BTreeMap<String, ProvenanceAssetRecord> = BTreeMap::new();
    for meta_path in &meta_files {
        let meta = AssetRegistry::validate_meta_file(meta_path)?;
        let asset_path = AssetRegistry::asset_path_from_sidecar(meta_path)
            .unwrap_or_else(|| meta_path.clone());
        let rel = rel_asset_path(&cfg.input, &asset_path);
        let rec = ProvenanceAssetRecord::from_asset_meta(
            meta.asset_id,
            &rel,
            &meta.kind,
            meta.ai_provenance.as_ref(),
        )?;
        sidecar_records.insert(normalize_prov_key(&asset_path), rec);
    }

    let mut records = Vec::new();
    let mut consumed_keys = HashSet::new();
    let mut seen_rel = HashSet::new();

    for (kind, group) in [
        ("mesh", meshes),
        ("texture", textures),
        ("audio", audios),
        ("authoring", aux_files),
    ] {
        for asset_path in group {
            let key = normalize_prov_key(asset_path);
            let rel = rel_asset_path(&cfg.input, asset_path);
            if !seen_rel.insert(rel.clone()) {
                continue;
            }
            if let Some(rec) = sidecar_records.get(&key) {
                consumed_keys.insert(key);
                records.push(rec.clone());
            } else {
                let id = AssetId::deterministic_from_path(&rel);
                records.push(ProvenanceAssetRecord::from_asset_meta(
                    id, &rel, kind, None,
                )?);
            }
        }
    }

    for (key, rec) in sidecar_records {
        if !consumed_keys.contains(&key) && seen_rel.insert(rec.path.clone()) {
            records.push(rec);
        }
    }

    Ok(records)
}

fn collect_inputs(
    root: &Path,
    skip_dir: Option<&Path>,
    meshes: &mut Vec<PathBuf>,
    textures: &mut Vec<PathBuf>,
    audios: &mut Vec<PathBuf>,
    aux_files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if root.is_file() {
        let ext = root
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if is_mesh_ext(&ext) {
            meshes.push(root.to_path_buf());
        } else if is_texture_ext(&ext) {
            textures.push(root.to_path_buf());
        } else if is_audio_extension(&ext) {
            audios.push(root.to_path_buf());
        } else {
            return Err(format!("unsupported input file extension '.{ext}'"));
        }
        return Ok(());
    }
    if !root.is_dir() {
        return Err(format!("input path '{}' does not exist", root.display()));
    }
    let skip_key = skip_dir.map(normalize_prov_key);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read dir '{}': {e}", dir.display()))?;
        let mut entries: Vec<PathBuf> = rd.filter_map(|r| r.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if skip_key.as_ref().is_some_and(|sk| *sk == normalize_prov_key(&p)) {
                    continue;
                }
                stack.push(p);
            } else {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if name.ends_with(ASSET_META_EXT) {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if is_mesh_ext(&ext) {
                    meshes.push(p);
                } else if is_texture_ext(&ext) {
                    textures.push(p);
                } else if is_audio_extension(&ext) {
                    audios.push(p);
                } else if is_aux_authoring_file(&p) {
                    aux_files.push(p);
                }
            }
        }
    }
    Ok(())
}

fn sanitize_entry(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "asset".to_string()
    } else {
        out
    }
}

fn pad_to_multiple_of_4_rgba8(
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<(u32, u32, Vec<u8>), String> {
    if w == 0 || h == 0 {
        return Err("cannot pad zero-dimension RGBA8 texture".to_string());
    }
    let pw = w
        .max(4)
        .checked_next_multiple_of(4)
        .ok_or_else(|| format!("texture width overflow ({w})"))?;
    let ph = h
        .max(4)
        .checked_next_multiple_of(4)
        .ok_or_else(|| format!("texture height overflow ({h})"))?;
    let expected_src = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| format!("RGBA8 source byte count overflow ({w}x{h})"))?;
    if rgba.len() < expected_src {
        return Err(format!(
            "RGBA8 buffer truncated: {} < {expected_src} ({w}x{h})",
            rgba.len()
        ));
    }
    if pw == w && ph == h {
        return Ok((w, h, rgba[..expected_src].to_vec()));
    }
    let padded_bytes = (pw as usize)
        .checked_mul(ph as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| format!("padded RGBA8 byte count overflow ({pw}x{ph})"))?;
    let mut out = vec![0u8; padded_bytes];
    for y in 0..ph {
        let sy = y.min(h.saturating_sub(1));
        for x in 0..pw {
            let sx = x.min(w.saturating_sub(1));
            let src = ((sy as usize) * (w as usize) + (sx as usize)) * 4;
            let dst = ((y as usize) * (pw as usize) + (x as usize)) * 4;
            out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    Ok((pw, ph, out))
}

fn encode_bc_mips(
    w: u32,
    h: u32,
    rgba: &[u8],
    is_srgb: bool,
    use_bc1_for_mips: bool,
) -> Result<(Vec<u8>, usize), String> {
    let (pw, ph, padded) = pad_to_multiple_of_4_rgba8(w, h, rgba)?;
    let mips = generate_mip_chain_rgba8(pw, ph, &padded, is_srgb);
    let mut blob = Vec::new();
    let mip_count = mips.len();
    blob.extend_from_slice(&(mip_count as u32).to_le_bytes());
    for (idx, (mw, mh, data)) in mips.into_iter().enumerate() {
        let (bmw, bmh, bdata) = pad_to_multiple_of_4_rgba8(mw, mh, &data)?;
        let compressed = if idx > 0 && use_bc1_for_mips {
            compress_rgba_to_bc1(bmw, bmh, &bdata)
        } else {
            compress_rgba_to_bc7_mode6(bmw, bmh, &bdata)
        };
        blob.extend_from_slice(&bmw.to_le_bytes());
        blob.extend_from_slice(&bmh.to_le_bytes());
        blob.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        blob.extend_from_slice(&compressed);
    }
    Ok((blob, mip_count))
}

fn serialize_lod_blob(lod: &aether_render::CookedMeshLod) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        16 + lod.positions.len() * 32 + lod.indices.len() * 4,
    );
    out.extend_from_slice(b"ALOD");
    out.extend_from_slice(&(lod.vertex_count as u32).to_le_bytes());
    out.extend_from_slice(&(lod.triangle_count as u32).to_le_bytes());
    out.extend_from_slice(&lod.ratio.to_le_bytes());
    for i in 0..lod.positions.len() {
        for f in lod.positions[i] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        let n = lod.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
        for f in n {
            out.extend_from_slice(&f.to_le_bytes());
        }
        let uv = lod.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        for f in uv {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    for &idx in &lod.indices {
        out.extend_from_slice(&idx.to_le_bytes());
    }
    out
}

fn run_cook(cfg: &CookCliConfig) -> Result<Value, String> {
    if !cfg.input.exists() {
        return Err(format!("input path '{}' does not exist", cfg.input.display()));
    }
    if cfg.output.exists() && cfg.output.is_file() {
        return Err(format!(
            "output path '{}' is an existing regular file, expected a directory",
            cfg.output.display()
        ));
    }

    let _platform = PlatformTarget::from_name(&cfg.target)
        .unwrap_or(PlatformTarget::PcDx12Ultra);

    let mut orm_checked = 0usize;
    if cfg.validate_orm {
        if cfg.input.is_dir() {
            orm_checked = validate_orm_directory(&cfg.input)?;
        } else {
            let sidecar = AssetRegistry::sidecar_path(&cfg.input);
            if sidecar.is_file() {
                let meta = AssetRegistry::validate_meta_file(&sidecar)?;
                validate_orm_meta(&meta, &sidecar.display().to_string())?;
                orm_checked = 1;
            }
        }
    }

    let mut meshes = Vec::new();
    let mut textures = Vec::new();
    let mut audios = Vec::new();
    let mut aux_files = Vec::new();
    collect_inputs(
        &cfg.input,
        Some(&cfg.output),
        &mut meshes,
        &mut textures,
        &mut audios,
        &mut aux_files,
    )?;

    let provenance_manifest = if cfg.provenance {
        let records = collect_provenance_records(cfg, &meshes, &textures, &audios, &aux_files)?;
        if meshes.is_empty() && textures.is_empty() && audios.is_empty() && records.is_empty() {
            return Err(format!(
                "no supported mesh, texture, or audio assets found in '{}'",
                cfg.input.display()
            ));
        }
        Some(build_provenance_manifest(&records)?)
    } else {
        if meshes.is_empty() && textures.is_empty() && audios.is_empty() {
            return Err(format!(
                "no supported mesh, texture, or audio assets found in '{}'",
                cfg.input.display()
            ));
        }
        None
    };

    fs::create_dir_all(&cfg.output).map_err(|e| {
        format!(
            "failed to create output directory '{}': {e}",
            cfg.output.display()
        )
    })?;

    let mut writer = ApakWriter::new();
    let mut used_entries: HashSet<String> = HashSet::new();
    fn unique_name(
        used_entries: &mut HashSet<String>,
        prefix: &str,
        stem: &str,
        ext: &str,
    ) -> String {
        let base = format!("{prefix}/{}.{ext}", sanitize_entry(stem));
        if used_entries.insert(base.clone()) {
            return base;
        }
        let mut idx = 1usize;
        loop {
            let cand = format!("{prefix}/{}_{idx}.{ext}", sanitize_entry(stem));
            if used_entries.insert(cand.clone()) {
                return cand;
            }
            idx += 1;
        }
    }

    let mut mesh_reports = Vec::new();
    let mut texture_reports = Vec::new();
    let mut audio_reports = Vec::new();
    let mut errors = Vec::new();

    for mesh_path in &meshes {
        let stem = mesh_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("mesh");
        let opts = ImportOptions {
            max_texture_dim: cfg.texture_dim,
            ..Default::default()
        };
        let scene = match import_asset(mesh_path, &opts) {
            Ok(s) => s,
            Err(e) => {
                if cfg.strict || meshes.len() == 1 {
                    return Err(e);
                }
                errors.push(format!("{}: {e}", mesh_path.display()));
                continue;
            }
        };

        let mut part_lod_counts = Vec::new();
        for (pidx, part) in scene.parts.iter().enumerate() {
            let positions: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.position).collect();
            let normals: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.normal).collect();
            let lods = cook_mesh_lods(
                &positions,
                &normals,
                &part.texcoords,
                &part.mesh.indices,
                &cfg.lods,
            );
            let counts: Vec<usize> = lods.iter().map(|l| l.triangle_count).collect();
            for (lidx, lod) in lods.iter().enumerate() {
                let entry = unique_name(
                    &mut used_entries,
                    "meshes",
                    &format!("{stem}_p{pidx}_lod{lidx}"),
                    "alod",
                );
                let blob = serialize_lod_blob(lod);
                writer.add_entry(&entry, &blob);
            }
            part_lod_counts.push(counts);
        }

        for (img_idx, img) in scene.images.iter().enumerate() {
            let is_linear = scene.parts.iter().any(|p| {
                p.metallic_roughness == Some(img_idx)
                    || p.normal == Some(img_idx)
                    || p.occlusion == Some(img_idx)
            });
            let (bc_blob, mips) =
                encode_bc_mips(img.width, img.height, &img.rgba, !is_linear, false)?;
            let entry = unique_name(
                &mut used_entries,
                "textures",
                &format!("{stem}_tex{img_idx}"),
                "bc7",
            );
            writer.add_entry(&entry, &bc_blob);
            texture_reports.push(json!({
                "entry": entry,
                "width": img.width,
                "height": img.height,
                "mips": mips,
                "srgb": !is_linear,
            }));
        }

        mesh_reports.push(json!({
            "source": mesh_path.display().to_string(),
            "parts": scene.parts.len(),
            "base_triangles": scene.total_triangles,
            "lod_triangles": part_lod_counts,
        }));
    }

    for tex_path in &textures {
        let stem = tex_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("texture");
        let img = match decode_image_file(tex_path) {
            Ok(i) => i,
            Err(e) => {
                if cfg.strict {
                    return Err(e);
                }
                errors.push(format!("{}: {e}", tex_path.display()));
                continue;
            }
        };
        let lower_stem = stem.to_ascii_lowercase();
        let is_linear = is_linear_only_stem(&lower_stem)
            || lower_stem
                .split(['_', '-', '.'])
                .any(|tok| matches!(tok, "n" | "ao" | "occlusion"));
        let use_bc1 = lower_stem.split(['_', '-', '.']).any(|tok| tok == "bc1");
        let (bc_blob, mips) = encode_bc_mips(img.width, img.height, &img.rgba, !is_linear, use_bc1)?;
        let entry = unique_name(
            &mut used_entries,
            "textures",
            stem,
            if use_bc1 { "bc1" } else { "bc7" },
        );
        writer.add_entry(&entry, &bc_blob);
        texture_reports.push(json!({
            "entry": entry,
            "source": tex_path.display().to_string(),
            "width": img.width,
            "height": img.height,
            "mips": mips,
            "srgb": !is_linear,
        }));
    }

    for audio_path in &audios {
        let (asset, raw_bytes) = match decode_audio_file(audio_path) {
            Ok(pair) => pair,
            Err(e) => {
                if cfg.strict {
                    return Err(e);
                }
                errors.push(format!("{}: {e}", audio_path.display()));
                continue;
            }
        };
        let cooked = cook_audio_bytes(
            &asset.name,
            Some(&raw_bytes),
            asset.format.as_str(),
            &asset.samples,
            asset.sample_rate,
            asset.channels,
        )?;
        let mut entry = cooked.entry_name.clone();
        if !used_entries.insert(entry.clone()) {
            entry = unique_name(&mut used_entries, "audio", &asset.name, "wav");
        }
        writer.add_audio_entry(&entry, &cooked.bytes);
        audio_reports.push(json!({
            "entry": entry,
            "source": audio_path.display().to_string(),
            "sample_rate": cooked.sample_rate,
            "channels": cooked.channels,
            "lufs_estimated": cooked.lufs_estimated,
            "bytes": cooked.bytes.len(),
        }));
    }

    let atlas_report: Option<Value> = if let Some(ref atlas_name) = cfg.pack_atlas {
        let mut sprites = Vec::new();
        for tex_path in &textures {
            let decoded = decode_image_file(tex_path)?;
            let name = tex_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("sprite")
                .to_string();
            sprites.push(AtlasSpriteInput {
                name,
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.rgba,
            });
        }
        let packed = pack_rgba_atlas(
            &sprites,
            AtlasPackConfig {
                max_dim: cfg.texture_dim.clamp(256, 4096),
                ..AtlasPackConfig::default()
            },
        )?;
        let safe_name = sanitize_entry(atlas_name);
        pack_atlas_into_apak(&mut writer, &format!("atlases/{safe_name}"), &packed)?;
        let png_path = cfg.output.join(format!("{safe_name}.png"));
        {
            let f = fs::File::create(&png_path)
                .map_err(|e| format!("failed to create atlas png '{}': {e}", png_path.display()))?;
            let mut enc = png::Encoder::new(f, packed.width, packed.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc
                .write_header()
                .map_err(|e| format!("failed to write atlas png header: {e}"))?;
            w.write_image_data(&packed.rgba)
                .map_err(|e| format!("failed to write atlas png data: {e}"))?;
        }
        let manifest_json = packed.manifest.to_json_value();
        let atlas_manifest_path = cfg.output.join(format!("{safe_name}.atlas.json"));
        fs::write(
            &atlas_manifest_path,
            serde_json::to_vec_pretty(&manifest_json).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("failed to write '{}': {e}", atlas_manifest_path.display()))?;
        Some(json!({
            "name": safe_name,
            "png_path": png_path.display().to_string(),
            "manifest_path": atlas_manifest_path.display().to_string(),
            "width": packed.width,
            "height": packed.height,
            "sprites": packed.manifest.regions.len(),
            "occupancy_ratio": packed.manifest.occupancy_ratio,
        }))
    } else {
        None
    };

    let manifest = json!({
        "ok": true,
        "target": cfg.target,
        "texture_dim": cfg.texture_dim,
        "lod_ratios": cfg.lods,
        "validate_orm": cfg.validate_orm,
        "orm_checked_files": orm_checked,
        "meshes_cooked": mesh_reports.len(),
        "textures_cooked": texture_reports.len(),
        "audio_cooked": audio_reports.len(),
        "atlas": atlas_report,
        "meshes": mesh_reports,
        "textures": texture_reports,
        "audio": audio_reports,
        "warnings": errors,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    writer.add_entry("cook_manifest.json", &manifest_bytes);

    let prov_bytes = if let Some(ref pm) = provenance_manifest {
        let pretty = pm.to_json_pretty()?;
        let bytes = format!("{pretty}\n").into_bytes();
        writer.add_entry("provenance_manifest.json", &bytes);
        Some(bytes)
    } else {
        None
    };

    let apak_bytes = writer.finish();
    let reader = ApakReader::open(&apak_bytes)?;
    reader.verify_all()?;
    let entry_count = reader.len();

    let apak_path = cfg.output.join("cooked.apak");
    fs::write(&apak_path, &apak_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", apak_path.display()))?;
    let manifest_path = cfg.output.join("cook_manifest.json");
    fs::write(&manifest_path, &manifest_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    let prov_path = if let Some(bytes) = prov_bytes {
        let p = cfg.output.join("provenance_manifest.json");
        fs::write(&p, &bytes)
            .map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
        Some(p)
    } else {
        None
    };

    Ok(json!({
        "ok": true,
        "apak_path": apak_path.display().to_string(),
        "apak_bytes": apak_bytes.len(),
        "apak_entries": entry_count,
        "manifest_path": manifest_path.display().to_string(),
        "provenance_manifest_path": prov_path.map(|p| p.display().to_string()),
        "meshes_cooked": manifest["meshes_cooked"],
        "textures_cooked": manifest["textures_cooked"],
        "audio_cooked": manifest["audio_cooked"],
        "atlas": manifest["atlas"],
        "orm_checked_files": orm_checked,
    }))
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(code) => process::exit(code),
    };
    match run_cook(&cfg) {
        Ok(summary) => {
            println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_else(|_| summary.to_string()));
        }
        Err(err) => {
            eprintln!("aether-cook error: {err}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let base = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let dir = base
                .join("aether_cook_unit_tests")
                .join(format!("{label}_{}_{}", std::process::id(), seq));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_test_obj(path: &Path) {
        fs::write(
            path,
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n",
        )
        .unwrap();
    }

    #[test]
    fn provenance_cook_handles_mixed_and_sidecarless_assets_and_rejects_bad_meta() {
        let td = TestDir::new("prov_cook");
        let in_dir = td.0.join("in");
        let out_dir = td.0.join("out");
        fs::create_dir_all(&in_dir).unwrap();

        let obj_p = in_dir.join("hero.obj");
        write_test_obj(&obj_p);
        let id = AssetId::new_v4();
        fs::write(
            AssetRegistry::sidecar_path(&obj_p),
            format!(
                r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_assisted","ai_generated":true,"provider":"forge3d_local","human_authored_ratio":0.6,"disclose_steam":true}}}}"#
            ),
        )
        .unwrap();
        // Sidecar-less auxiliary audio & story files
        let wav = aether_core::encode_wav(&aether_core::synth_sfx(aether_core::SfxPreset::Chime, 48_000), 48_000);
        fs::write(in_dir.join("sfx.wav"), wav).unwrap();
        fs::write(in_dir.join("story.ink.json"), r#"{"inkVersion":21,"root":[]}"#).unwrap();

        let cfg = CookCliConfig {
            input: in_dir.clone(),
            output: out_dir.clone(),
            target: "windows".to_string(),
            texture_dim: 64,
            lods: vec![1.0, 0.5],
            validate_orm: false,
            provenance: true,
            strict: true,
            pack_atlas: None,
        };
        let summary = run_cook(&cfg).expect("provenance cook succeeds");
        assert_eq!(summary["ok"], true);
        let manifest_path = out_dir.join("provenance_manifest.json");
        assert!(manifest_path.is_file());
        let doc: Value = serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(doc["steam_disclosure"]["uses_generative_ai"], true);
        assert_eq!(doc["steam_disclosure"]["contains_ai_generated"], true);
        assert_eq!(doc["steam_disclosure"]["disclosure_required"], true);
        assert!(doc["assets"].as_array().unwrap().len() >= 3);

        // Corrupt JSON meta must fail
        fs::write(in_dir.join("bad.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        fs::write(in_dir.join("bad.obj.aether.meta"), "{corrupt").unwrap();
        assert!(run_cook(&cfg).is_err());

        // Unknown origin must fail
        fs::remove_file(in_dir.join("bad.obj.aether.meta")).unwrap();
        let bad_id = AssetId::new_v4();
        fs::write(
            in_dir.join("bad.obj.aether.meta"),
            format!(
                r#"{{"schema_version":1,"asset_id":"{bad_id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"alien_unknown_origin_999"}}}}"#
            ),
        )
        .unwrap();
        assert!(run_cook(&cfg).is_err());
    }

    #[test]
    fn provenance_cook_allows_meta_only_dir_and_rejects_empty_dir() {
        let td = TestDir::new("prov_meta_only");
        let empty_dir = td.0.join("empty");
        let meta_only_dir = td.0.join("meta_only");
        let out_dir = td.0.join("out");
        fs::create_dir_all(&empty_dir).unwrap();
        fs::create_dir_all(&meta_only_dir).unwrap();

        let empty_cfg = CookCliConfig {
            input: empty_dir,
            output: out_dir.clone(),
            target: "windows".to_string(),
            texture_dim: 64,
            lods: vec![1.0],
            validate_orm: false,
            provenance: true,
            strict: true,
            pack_atlas: None,
        };
        assert!(run_cook(&empty_cfg).is_err());

        let id = AssetId::new_v4();
        fs::write(
            meta_only_dir.join("stone_albedo.png.aether.meta"),
            format!(
                r#"{{"schema_version":1,"asset_id":"{id}","kind":"texture","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_assisted","ai_generated":true,"provider":"comfyui_local","human_authored_ratio":0.7,"disclose_steam":true}}}}"#
            ),
        )
        .unwrap();
        let meta_cfg = CookCliConfig {
            input: meta_only_dir,
            output: out_dir.clone(),
            ..empty_cfg
        };
        let summary = run_cook(&meta_cfg).expect("meta-only provenance cook succeeds");
        assert_eq!(summary["ok"], true);
        assert!(out_dir.join("provenance_manifest.json").is_file());
    }

    #[test]
    fn pad_to_multiple_of_4_rejects_overflow_and_occlusion_cooks_linear_t5() {
        assert!(pad_to_multiple_of_4_rgba8(0x8000_0000, 0x8000_0000, &[0u8; 16]).is_err());
        assert!(pad_to_multiple_of_4_rgba8(4, 4, &[0u8; 12]).is_err());

        // Verify ao_only.glb occlusionTexture is cooked with srgb == false
        let td = TestDir::new("ao_only_cook");
        let in_dir = td.0.join("in");
        let out_dir = td.0.join("out");
        fs::create_dir_all(&in_dir).unwrap();

        // 2x2 PNG bytes
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[180u8; 16]).unwrap();
        }
        // Minimal GLB with POSITION + TEXCOORD_0 + occlusionTexture
        let mut bin = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        for f in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let img_offset = bin.len();
        bin.extend_from_slice(&png_bytes);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let doc = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "material": 0 }] }],
            "materials": [{ "occlusionTexture": { "index": 0 } }],
            "textures": [{ "source": 0 }],
            "images": [{ "bufferView": 2, "mimeType": "image/png" }],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
                { "buffer": 0, "byteOffset": img_offset, "byteLength": png_bytes.len() }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }
            ]
        });
        let mut json_chunk = serde_json::to_vec(&doc).unwrap();
        while !json_chunk.len().is_multiple_of(4) {
            json_chunk.push(b' ');
        }
        let total_len = 12 + 8 + json_chunk.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_chunk);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);
        fs::write(in_dir.join("ao_only.glb"), &glb).unwrap();

        let cfg = CookCliConfig {
            input: in_dir,
            output: out_dir.clone(),
            target: "windows".to_string(),
            texture_dim: 64,
            lods: vec![1.0],
            validate_orm: false,
            provenance: false,
            strict: true,
            pack_atlas: None,
        };
        let summary = run_cook(&cfg).expect("ao_only.glb cook succeeds");
        assert_eq!(summary["ok"], true);
        let cook_manifest: Value =
            serde_json::from_str(&fs::read_to_string(out_dir.join("cook_manifest.json")).unwrap())
                .unwrap();
        let tex0 = &cook_manifest["textures"].as_array().unwrap()[0];
        assert_eq!(tex0["srgb"], false, "occlusionTexture must be cooked linear: {tex0}");
    }

    #[test]
    fn standalone_texture_stem_tokenization_preserves_srgb_for_storm_albedo_and_linear_for_hero_orm() {
        let td = TestDir::new("stem_tok");
        let in_dir = td.0.join("in");
        let out_dir = td.0.join("out");
        fs::create_dir_all(&in_dir).unwrap();

        let write_png = |path: &Path| {
            let mut png_bytes = Vec::new();
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[160u8; 64]).unwrap();
            drop(w);
            fs::write(path, png_bytes).unwrap();
        };

        write_png(&in_dir.join("storm_albedo_01.png"));
        write_png(&in_dir.join("normalmap_albedo.png"));
        write_png(&in_dir.join("rough_stone_albedo.png"));
        write_png(&in_dir.join("hero_orm_01.png"));
        write_png(&in_dir.join("hero_normal_01.png"));

        let cfg = CookCliConfig {
            input: in_dir,
            output: out_dir.clone(),
            target: "windows".to_string(),
            texture_dim: 64,
            lods: vec![1.0],
            validate_orm: false,
            provenance: false,
            strict: true,
            pack_atlas: None,
        };
        let summary = run_cook(&cfg).expect("stem tokenization cook succeeds");
        assert_eq!(summary["ok"], true);

        let cook_manifest: Value =
            serde_json::from_str(&fs::read_to_string(out_dir.join("cook_manifest.json")).unwrap())
                .unwrap();
        let textures = cook_manifest["textures"].as_array().unwrap();
        let srgb_for = |needle: &str| -> bool {
            textures
                .iter()
                .find(|t| {
                    t["source"]
                        .as_str()
                        .is_some_and(|s| s.ends_with(needle))
                })
                .and_then(|t| t["srgb"].as_bool())
                .unwrap_or_else(|| panic!("missing texture {needle} in {textures:?}"))
        };

        assert!(srgb_for("storm_albedo_01.png"), "storm_albedo_01 must cook srgb");
        assert!(srgb_for("normalmap_albedo.png"), "normalmap_albedo must cook srgb");
        assert!(srgb_for("rough_stone_albedo.png"), "rough_stone_albedo must cook srgb");
        assert!(!srgb_for("hero_orm_01.png"), "hero_orm_01 must cook linear");
        assert!(!srgb_for("hero_normal_01.png"), "hero_normal_01 must cook linear");
    }
}
