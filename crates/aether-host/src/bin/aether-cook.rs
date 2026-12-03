//! Standalone CLI asset cooker (`P07`) for Aether Engine.
//!
//! Validates glTF assets, checks ORM linear/sRGB metadata (`--validate-orm`),
//! decodes textures (PNG/JPEG/HDR/TGA/BMP/WebP/EXR/KTX2/BasisU) and audio
//! (WAV/FLAC/OGG/OPUS), generates `meshopt` LOD0-LOD3 chains, pre-filters mipmaps,
//! compresses BC7/BC1 textures, and writes checksum-verified v1 `.apak` bundles.

use aether_core::asset_meta::{AssetRegistry, ASSET_META_EXT};
use aether_host::asset_import::{
    decode_audio_file, decode_image_file, import_asset, is_audio_extension, ImportOptions,
};
use aether_render::{
    compress_rgba_to_bc1, compress_rgba_to_bc7_mode6, cook_audio_bytes, cook_mesh_lods,
    generate_mip_chain_rgba8, validate_orm_directory, validate_orm_meta, ApakReader, ApakWriter,
    PlatformTarget,
};
use serde_json::{json, Value};
use std::collections::HashSet;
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
    strict: bool,
}

fn print_usage() {
    eprintln!(
        "usage: aether-cook --input <file_or_dir> --output <out_dir> [--target <platform>] [--texture-dim <px>] [--lods <1.0,0.75,0.5,0.25>] [--validate-orm] [--strict]"
    );
}

fn parse_args() -> Result<CookCliConfig, i32> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut target = "windows".to_string();
    let mut texture_dim: u32 = 1024;
    let mut lods: Vec<f32> = vec![1.0, 0.75, 0.50, 0.25];
    let mut validate_orm = false;
    let mut strict = false;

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
            "--strict" => {
                strict = true;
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
        strict,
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

fn collect_inputs(
    root: &Path,
    meshes: &mut Vec<PathBuf>,
    textures: &mut Vec<PathBuf>,
    audios: &mut Vec<PathBuf>,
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
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read dir '{}': {e}", dir.display()))?;
        let mut entries: Vec<PathBuf> = rd.filter_map(|r| r.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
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

fn pad_to_multiple_of_4_rgba8(w: u32, h: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let pw = w.max(4).div_ceil(4) * 4;
    let ph = h.max(4).div_ceil(4) * 4;
    if pw == w && ph == h {
        return (w, h, rgba.to_vec());
    }
    let mut out = vec![0u8; (pw as usize) * (ph as usize) * 4];
    for y in 0..ph {
        let sy = y.min(h.saturating_sub(1));
        for x in 0..pw {
            let sx = x.min(w.saturating_sub(1));
            let src = ((sy * w + sx) as usize) * 4;
            let dst = ((y * pw + x) as usize) * 4;
            if src + 4 <= rgba.len() {
                out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
            }
        }
    }
    (pw, ph, out)
}

fn encode_bc_mips(
    w: u32,
    h: u32,
    rgba: &[u8],
    is_srgb: bool,
    use_bc1_for_mips: bool,
) -> (Vec<u8>, usize) {
    let (pw, ph, padded) = pad_to_multiple_of_4_rgba8(w, h, rgba);
    let mips = generate_mip_chain_rgba8(pw, ph, &padded, is_srgb);
    let mut blob = Vec::new();
    let mip_count = mips.len();
    blob.extend_from_slice(&(mip_count as u32).to_le_bytes());
    for (idx, (mw, mh, data)) in mips.into_iter().enumerate() {
        let (bmw, bmh, bdata) = pad_to_multiple_of_4_rgba8(mw, mh, &data);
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
    (blob, mip_count)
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
    collect_inputs(&cfg.input, &mut meshes, &mut textures, &mut audios)?;

    if meshes.is_empty() && textures.is_empty() && audios.is_empty() {
        return Err(format!(
            "no supported mesh, texture, or audio assets found in '{}'",
            cfg.input.display()
        ));
    }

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
                p.metallic_roughness == Some(img_idx) || p.normal == Some(img_idx)
            });
            let (bc_blob, mips) =
                encode_bc_mips(img.width, img.height, &img.rgba, !is_linear, false);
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
        let is_linear = lower_stem.contains("orm")
            || lower_stem.contains("normal")
            || lower_stem.contains("rough")
            || lower_stem.contains("metal")
            || lower_stem.ends_with("_n");
        let use_bc1 = lower_stem.contains("bc1");
        let (bc_blob, mips) = encode_bc_mips(img.width, img.height, &img.rgba, !is_linear, use_bc1);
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
        "meshes": mesh_reports,
        "textures": texture_reports,
        "audio": audio_reports,
        "warnings": errors,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    writer.add_entry("cook_manifest.json", &manifest_bytes);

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

    Ok(json!({
        "ok": true,
        "apak_path": apak_path.display().to_string(),
        "apak_bytes": apak_bytes.len(),
        "apak_entries": entry_count,
        "manifest_path": manifest_path.display().to_string(),
        "meshes_cooked": manifest["meshes_cooked"],
        "textures_cooked": manifest["textures_cooked"],
        "audio_cooked": manifest["audio_cooked"],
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
