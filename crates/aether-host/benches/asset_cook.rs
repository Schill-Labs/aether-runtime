//! Reproducible P17 benchmark: asset import + meshopt LOD0-3 + mip/BC7 + audio cook +
//! `.apak` round-trip + Steam/USCO provenance manifest throughput (`assets/sec`, `ms`, JSON stdout).

use aether_core::asset_meta::{AiProvenance, AssetRegistry};
use aether_core::{encode_wav, synth_sfx, SfxPreset};
use aether_host::asset_import::{decode_audio_file, decode_image_file, import_asset, ImportOptions};
use aether_render::asset_cook::{build_provenance_manifest, ProvenanceAssetRecord};
use aether_render::{
    compress_rgba_to_bc7_mode6, cook_audio_bytes, cook_mesh_lods, generate_mip_chain_rgba8,
    ApakReader, ApakWriter,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("bench_scratch").join(format!("asset_cook_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create bench scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_sphere_obj(path: &Path, lat_steps: usize, lon_steps: usize) {
    let mut out = String::from("# Aether asset_cook bench sphere\n");
    for iy in 0..=lat_steps {
        let v = iy as f32 / lat_steps as f32;
        let theta = v * std::f32::consts::PI;
        for ix in 0..=lon_steps {
            let u = ix as f32 / lon_steps as f32;
            let phi = u * std::f32::consts::TAU;
            let x = theta.sin() * phi.cos();
            let y = theta.cos();
            let z = theta.sin() * phi.sin();
            out.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
            out.push_str(&format!("vt {u:.5} {v:.5}\n"));
            out.push_str(&format!("vn {x:.5} {y:.5} {z:.5}\n"));
        }
    }
    let stride = lon_steps + 1;
    for iy in 0..lat_steps {
        for ix in 0..lon_steps {
            let i0 = iy * stride + ix + 1;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            if iy > 0 {
                out.push_str(&format!("f {i0}/{i0}/{i0} {i2}/{i2}/{i2} {i1}/{i1}/{i1}\n"));
            }
            if iy + 1 < lat_steps {
                out.push_str(&format!("f {i1}/{i1}/{i1} {i2}/{i2}/{i2} {i3}/{i3}/{i3}\n"));
            }
        }
    }
    fs::write(path, out).expect("write bench obj");
}

fn write_checker_png(path: &Path, w: u32, h: u32) {
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) as usize) * 4;
            let c = if ((x / 8) ^ (y / 8)) & 1 == 0 { 200 } else { 65 };
            rgba[i] = c;
            rgba[i + 1] = c.saturating_sub(20);
            rgba[i + 2] = 140;
            rgba[i + 3] = 255;
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .expect("png header")
            .write_image_data(&rgba)
            .expect("png data");
    }
    fs::write(path, png_bytes).expect("write bench png");
}

fn run_single_pipeline(
    mesh_path: &Path,
    tex_path: &Path,
    audio_path: &Path,
) -> Result<(usize, usize, usize, usize), String> {
    let mut mesh_meta = AssetRegistry::load_or_create_meta(mesh_path, "mesh", None)?;
    mesh_meta.ai_provenance = Some(AiProvenance {
        origin: "ai_assisted".to_string(),
        ai_generated: Some(true),
        provider: Some("forge3d_local".to_string()),
        human_authored_ratio: Some(0.65),
        disclose_steam: Some(true),
        ..Default::default()
    });
    let tex_meta = AssetRegistry::load_or_create_meta(tex_path, "texture", None)?;
    let audio_meta = AssetRegistry::load_or_create_meta(audio_path, "audio", None)?;

    let scene = import_asset(mesh_path, &ImportOptions::default())?;
    let mut writer = ApakWriter::new();
    let mut lod_levels = 0usize;
    for (pidx, part) in scene.parts.iter().enumerate() {
        let pos: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.position).collect();
        let nrm: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.normal).collect();
        let lods = cook_mesh_lods(&pos, &nrm, &part.texcoords, &part.mesh.indices, &[1.0, 0.75, 0.5, 0.25]);
        lod_levels = lods.len();
        for (lidx, lod) in lods.iter().enumerate() {
            let mut blob = Vec::with_capacity(lod.positions.len() * 12 + lod.indices.len() * 4);
            for p in &lod.positions {
                for f in p {
                    blob.extend_from_slice(&f.to_le_bytes());
                }
            }
            for idx in &lod.indices {
                blob.extend_from_slice(&idx.to_le_bytes());
            }
            writer.add_entry(&format!("meshes/p{pidx}_lod{lidx}.alod"), &blob);
        }
    }

    let img = decode_image_file(tex_path)?;
    let mips = generate_mip_chain_rgba8(img.width, img.height, &img.rgba, true);
    let mut bc7_total = 0usize;
    for (midx, (mw, mh, data)) in mips.iter().enumerate() {
        let bc7 = compress_rgba_to_bc7_mode6(*mw, *mh, data);
        bc7_total += bc7.len();
        writer.add_entry(&format!("textures/albedo_m{midx}.bc7"), &bc7);
    }

    let (audio, raw_audio) = decode_audio_file(audio_path)?;
    let cooked_audio = cook_audio_bytes(
        &audio.name,
        Some(&raw_audio),
        audio.format.as_str(),
        &audio.samples,
        audio.sample_rate,
        audio.channels,
    )?;
    writer.add_audio_entry(&cooked_audio.entry_name, &cooked_audio.bytes);

    let records = vec![
        ProvenanceAssetRecord::from_asset_meta(
            mesh_meta.asset_id,
            "bench_sphere.obj",
            "mesh",
            mesh_meta.ai_provenance.as_ref(),
        )?,
        ProvenanceAssetRecord::from_asset_meta(
            tex_meta.asset_id,
            "bench_albedo.png",
            "texture",
            tex_meta.ai_provenance.as_ref(),
        )?,
        ProvenanceAssetRecord::from_asset_meta(
            audio_meta.asset_id,
            "bench_chime.wav",
            "audio",
            audio_meta.ai_provenance.as_ref(),
        )?,
    ];
    let manifest = build_provenance_manifest(&records)?;
    let manifest_json = manifest.to_json_pretty()?;
    writer.add_entry("provenance_manifest.json", manifest_json.as_bytes());

    let apak_bytes = writer.finish();
    let reader = ApakReader::open(&apak_bytes)?;
    reader.verify_all()?;

    Ok((lod_levels, bc7_total, apak_bytes.len(), reader.len()))
}

fn main() {
    let scratch = ScratchDir::new();
    let mesh_path = scratch.0.join("bench_sphere.obj");
    let tex_path = scratch.0.join("bench_albedo.png");
    let audio_path = scratch.0.join("bench_chime.wav");

    write_sphere_obj(&mesh_path, 12, 18);
    write_checker_png(&tex_path, 64, 64);
    let wav_bytes = encode_wav(&synth_sfx(SfxPreset::Chime, 48_000), 48_000);
    fs::write(&audio_path, wav_bytes).expect("write bench wav");

    // Warmup
    run_single_pipeline(&mesh_path, &tex_path, &audio_path).expect("warmup cook");

    let iterations = 6usize;
    let assets_per_iter = 3usize;
    let t0 = Instant::now();
    let mut last_stats = (0usize, 0usize, 0usize, 0usize);
    for _ in 0..iterations {
        last_stats = run_single_pipeline(&mesh_path, &tex_path, &audio_path).expect("cook iter");
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let total_assets = iterations * assets_per_iter;
    let assets_per_sec = total_assets as f64 / (total_ms / 1000.0).max(1e-6);
    let ms_per_pipeline = total_ms / iterations as f64;
    let pass = last_stats.0 == 4 && last_stats.1 > 0 && last_stats.2 > 0 && last_stats.3 >= 6 && assets_per_sec > 0.0;

    println!(
        "{{\"bench\":\"asset_cook\",\"iterations\":{},\"assets_cooked\":{},\"ms\":{:.3},\"ms_per_pipeline\":{:.3},\"assets_per_sec\":{:.3},\"lod_levels\":{},\"bc7_bytes\":{},\"apak_bytes\":{},\"apak_entries\":{},\"pass\":{}}}",
        iterations,
        total_assets,
        total_ms,
        ms_per_pipeline,
        assets_per_sec,
        last_stats.0,
        last_stats.1,
        last_stats.2,
        last_stats.3,
        pass
    );

    if !pass {
        std::process::exit(1);
    }
}
