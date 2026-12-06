//! Standalone CLI asset cooker for Aether Engine.
//!
//! * Content-addressed and incremental: every asset is keyed by SHA-256 of its source bytes (plus
//!   the files it references), the import settings, the target and the cooker version. Unchanged
//!   assets are read back from the local derived-data cache; when nothing at all changed the
//!   output pak is not even rewritten.
//! * Parallel across assets and, for large textures, across block rows.
//! * Honours `--target`: texture size caps per platform, an unknown target is an error, ASTC
//!   targets (Quest 3, Vision Pro) cook ASTC 6x6 (normals ASTC 4x4 luminance+alpha) and every other
//!   target cooks BC7 (normals BC5). `--texture-format` and `--texture-quality` override the
//!   choice. Already-compressed KTX2 inputs are repacked without re-encoding. `server` drops
//!   everything a headless server never reads (textures, audio, shaders) and keeps collision geometry.
//! * Writes APAK v3 (memory-mappable, per-entry LZ4, SHA-256, optional authenticated encryption).
//!
//! Subcommands: `package`, `patch`, `verify`, `synth`, `symbolicate` (see `--help`).

#[path = "aether_cook/package.rs"]
mod package;
#[path = "aether_cook/synth.rs"]
mod synth;

use aether_core::asset_meta::{AssetId, AssetRegistry, ASSET_META_EXT};
use aether_host::asset_import::{
    decode_audio_file, decode_image_file, import_asset, is_audio_extension, ImportOptions,
};
use aether_pak::ddc::{derive_key, Ddc};
use aether_pak::pak::{prepare_entry, write_patch};
use aether_pak::{sha256, to_hex, CompressionMode, Pak, PakStack, PakWriter, WriterOptions};
use aether_render::asset_cook::{
    build_provenance_manifest, is_linear_only_stem, ProvenanceAssetRecord,
};
use aether_render::tex_codec::{self, TexFormat, TexQuality};
use aether_render::{
    cook_audio_bytes, cook_mesh_lods,
    generate_mip_chain_rgba8, pack_atlas_into_apak, pack_rgba_atlas, validate_orm_directory,
    validate_orm_meta, ApakReader, ApakWriter, AtlasPackConfig, AtlasSpriteInput, PlatformTarget,
};
use rayon::prelude::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Bump when the cooked output of any asset kind can change for the same inputs.
pub const COOKER_VERSION: &str = concat!("aether-cook/", env!("CARGO_PKG_VERSION"), "/pipeline-4");
const DEFAULT_CACHE_MB: u64 = 4096;

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildConfig {
    Debug,
    Development,
    Test,
    Shipping,
}

impl BuildConfig {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "debug" => Some(Self::Debug),
            "development" | "dev" => Some(Self::Development),
            "test" => Some(Self::Test),
            "shipping" | "ship" => Some(Self::Shipping),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Development => "development",
            Self::Test => "test",
            Self::Shipping => "shipping",
        }
    }
    /// Default pak compression: debug cooks favour speed, everything else ships LZ4.
    fn default_compression(self) -> CompressionMode {
        match self {
            Self::Debug => CompressionMode::None,
            _ => CompressionMode::Lz4,
        }
    }
}

#[derive(Clone)]
pub struct CookCliConfig {
    pub input: PathBuf,
    pub output: PathBuf,
    pub target: String,
    pub texture_dim: u32,
    pub lods: Vec<f32>,
    pub validate_orm: bool,
    pub provenance: bool,
    pub strict: bool,
    pub pack_atlas: Option<String>,
    pub cache_dir: Option<PathBuf>,
    pub no_cache: bool,
    pub cache_mb: u64,
    pub threads: Option<usize>,
    pub compression: Option<CompressionMode>,
    pub key: Option<[u8; 32]>,
    pub config: BuildConfig,
    pub scene: Option<PathBuf>,
    pub force: bool,
    pub ffmpeg: bool,
    /// BC7/ASTC encoder effort.
    pub texture_quality: TexQuality,
    /// `auto`, `bc`, `bc1`, `bc7` or `astcNxM` (4x4, 6x6, 8x8 ...).
    pub texture_format: String,
}

impl CookCliConfig {
    pub fn new(input: PathBuf, output: PathBuf) -> Self {
        Self {
            input,
            output,
            target: "windows".to_string(),
            texture_dim: 1024,
            lods: vec![1.0, 0.75, 0.50, 0.25],
            validate_orm: false,
            provenance: false,
            strict: false,
            pack_atlas: None,
            cache_dir: None,
            no_cache: false,
            cache_mb: DEFAULT_CACHE_MB,
            threads: None,
            compression: None,
            key: None,
            config: BuildConfig::Development,
            scene: None,
            force: false,
            ffmpeg: false,
            texture_quality: TexQuality::Normal,
            texture_format: "auto".to_string(),
        }
    }
}

/// The outcome of resolving `--target`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSpec {
    /// Stable name used in cache keys and manifests.
    pub canonical: String,
    pub server: bool,
    /// Largest texture edge this platform budgets for.
    pub max_texture_dim: u32,
    /// The platform samples ASTC, not BC (mobile and XR).
    pub astc: bool,
    /// The platform samples ETC2/EAC (GLES 3 class devices).
    pub etc2: bool,
}

pub fn resolve_target(name: &str) -> Result<TargetSpec, String> {
    let n = name.trim().to_ascii_lowercase().replace('-', "_");
    if n == "server" || n == "dedicated_server" {
        return Ok(TargetSpec { canonical: "server".to_string(), server: true, max_texture_dim: 0, astc: false, etc2: false });
    }
    if matches!(n.as_str(), "android" | "android_gles" | "gles" | "gles3") {
        return Ok(TargetSpec { canonical: "AndroidGles".to_string(), server: false, max_texture_dim: 2048, astc: false, etc2: true });
    }
    let Some(pt) = PlatformTarget::from_name(&n) else {
        return Err(format!(
            "unknown --target '{name}': use server, android_gles, windows, linux, steam_deck, macos, xbox, xbox_series_s, ps5, ps5_pro, switch, switch_handheld, switch2, switch2_handheld, pcvr, psvr2"
        ));
    };
    let max = match pt {
        PlatformTarget::PcDx12Ultra
        | PlatformTarget::PcVulkanUltra
        | PlatformTarget::MacAppleSilicon
        | PlatformTarget::XboxSeriesX
        | PlatformTarget::PlayStation5
        | PlatformTarget::PlayStation5Pro
        | PlatformTarget::PcvrOpenXrUltra => 4096,
        PlatformTarget::PcMinSpec
        | PlatformTarget::XboxSeriesS
        | PlatformTarget::Switch2Docked
        | PlatformTarget::Switch2Handheld
        | PlatformTarget::PlayStationVr2 => 2048,
        PlatformTarget::SwitchDocked | PlatformTarget::SwitchHandheld => 1024,
        PlatformTarget::MetaQuest3 | PlatformTarget::AppleVisionPro => 2048,
    };
    let astc = matches!(pt, PlatformTarget::MetaQuest3 | PlatformTarget::AppleVisionPro);
    Ok(TargetSpec { canonical: format!("{pt:?}"), server: false, max_texture_dim: max, astc, etc2: false })
}

fn print_usage() {
    eprintln!(
        "usage: aether-cook --input <file_or_dir> --output <out_dir> [--target <platform|server>] [--config <debug|development|test|shipping>] [--texture-dim <px>] [--texture-quality <fast|normal|slow>] [--texture-format <auto|bc|bc1|bc7|etc2|astc4x4|astc6x6|astc8x8>] [--lods <1.0,0.75,0.5,0.25>] [--validate-orm] [--provenance] [--strict] [--pack-atlas <name>] [--scene <file.aether>] [--cache-dir <dir>] [--cache-mb <N>] [--no-cache] [--force] [--threads <N>] [--compress <none|lz4>] [--key-hex <64hex> | --key-env <VAR> | --key-file <path>] [--ffmpeg]\n\
         subcommands:\n  \
         aether-cook package --target <t> --input <dir> --output <dir> [--name <Game>] [--bin-dir <dir>] [--zip] [--encrypt] [--smoke] [cook flags]\n  \
         aether-cook patch --base <base.apak> --new <new.apak> --output <patch.apak> [--key-hex <64hex>]\n  \
         aether-cook verify <pak.apak> [--patch <patch.apak>]... [--key-hex <64hex>]\n  \
         aether-cook synth --output <dir> --mb <N> [--seed <N>]\n  \
         aether-cook symbolicate --report <crash.json> --symbols <file.pdb> [--output <out.json>]"
    );
}

pub fn parse_hex32(raw: &str, what: &str) -> Result<[u8; 32], String> {
    let t = raw.trim();
    if t.len() != 64 || !t.is_ascii() {
        return Err(format!("{what}: expected 64 hexadecimal characters"));
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16)
            .map_err(|_| format!("{what}: invalid hexadecimal character"))?;
    }
    Ok(out)
}

/// Extra flags only `package` understands.
#[derive(Default)]
pub struct PackageOpts {
    pub name: Option<String>,
    pub bin_dir: Option<PathBuf>,
    pub zip: bool,
    pub encrypt: bool,
    pub smoke: bool,
}

fn parse_args(
    mut args: impl Iterator<Item = String>,
    allow_package: bool,
) -> Result<(CookCliConfig, PackageOpts), i32> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut cfg = CookCliConfig::new(PathBuf::new(), PathBuf::new());
    let mut texture_dim_explicit = false;
    let mut popts = PackageOpts::default();
    let mut compression: Option<CompressionMode> = None;

    macro_rules! need {
        ($flag:expr, $what:expr) => {
            match args.next() {
                Some(v) => v,
                None => {
                    eprintln!("aether-cook error: {} requires {}", $flag, $what);
                    return Err(2);
                }
            }
        };
    }

    while let Some(flag) = args.next() {
        match flag.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Err(0);
            }
            "--input" | "-i" => input = Some(PathBuf::from(need!("--input", "a path"))),
            "--output" | "-o" => output = Some(PathBuf::from(need!("--output", "a directory path"))),
            "--target" | "-t" => cfg.target = need!("--target", "a platform name"),
            "--texture-dim" => {
                let val = need!("--texture-dim", "an integer");
                cfg.texture_dim = match val.parse::<u32>() {
                    Ok(n) if n >= 4 => n.clamp(4, 4096),
                    _ => {
                        eprintln!("aether-cook error: invalid --texture-dim '{val}'");
                        return Err(2);
                    }
                };
                texture_dim_explicit = true;
            }
            "--texture-quality" => {
                let val = need!("--texture-quality", "fast, normal or slow");
                cfg.texture_quality = match TexQuality::from_name(&val) {
                    Some(q) => q,
                    None => {
                        eprintln!("aether-cook error: invalid --texture-quality '{val}' (fast, normal, slow)");
                        return Err(2);
                    }
                };
            }
            "--texture-format" => {
                let val = need!("--texture-format", "auto, bc, bc1, bc7 or astcNxM");
                if let Err(e) = parse_texture_format(&val) {
                    eprintln!("aether-cook error: {e}");
                    return Err(2);
                }
                cfg.texture_format = val.to_ascii_lowercase();
            }
            "--lods" => {
                let val = need!("--lods", "comma-separated ratios");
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
                cfg.lods = parsed;
            }
            "--validate-orm" => cfg.validate_orm = true,
            "--provenance" => cfg.provenance = true,
            "--strict" => cfg.strict = true,
            "--pack-atlas" => cfg.pack_atlas = Some(need!("--pack-atlas", "an atlas name")),
            "--scene" => cfg.scene = Some(PathBuf::from(need!("--scene", "a .aether file"))),
            "--cache-dir" => cfg.cache_dir = Some(PathBuf::from(need!("--cache-dir", "a directory"))),
            "--cache-mb" => {
                let val = need!("--cache-mb", "an integer");
                cfg.cache_mb = match val.parse::<u64>() {
                    Ok(n) => n,
                    Err(_) => {
                        eprintln!("aether-cook error: invalid --cache-mb '{val}'");
                        return Err(2);
                    }
                };
            }
            "--no-cache" => cfg.no_cache = true,
            "--force" => cfg.force = true,
            "--ffmpeg" => cfg.ffmpeg = true,
            "--threads" => {
                let val = need!("--threads", "an integer");
                match val.parse::<usize>() {
                    Ok(n) if n >= 1 => cfg.threads = Some(n),
                    _ => {
                        eprintln!("aether-cook error: invalid --threads '{val}'");
                        return Err(2);
                    }
                }
            }
            "--compress" => {
                compression = Some(match need!("--compress", "none or lz4").as_str() {
                    "none" => CompressionMode::None,
                    "lz4" => CompressionMode::Lz4,
                    other => {
                        eprintln!("aether-cook error: invalid --compress '{other}' (none|lz4)");
                        return Err(2);
                    }
                });
            }
            "--config" => {
                let val = need!("--config", "debug|development|test|shipping");
                match BuildConfig::parse(&val) {
                    Some(c) => cfg.config = c,
                    None => {
                        eprintln!("aether-cook error: invalid --config '{val}'");
                        return Err(2);
                    }
                }
            }
            "--key-hex" => {
                let val = need!("--key-hex", "64 hex characters");
                match parse_hex32(&val, "--key-hex") {
                    Ok(k) => cfg.key = Some(k),
                    Err(e) => {
                        eprintln!("aether-cook error: {e}");
                        return Err(2);
                    }
                }
            }
            "--key-env" => {
                let var = need!("--key-env", "a variable name");
                let parsed = std::env::var(&var)
                    .map_err(|_| format!("environment variable '{var}' is not set"))
                    .and_then(|v| parse_hex32(&v, "--key-env"));
                match parsed {
                    Ok(k) => cfg.key = Some(k),
                    Err(e) => {
                        eprintln!("aether-cook error: {e}");
                        return Err(2);
                    }
                }
            }
            "--key-file" => {
                let path = need!("--key-file", "a path");
                let parsed = fs::read_to_string(&path)
                    .map_err(|e| format!("read key file '{path}': {e}"))
                    .and_then(|v| parse_hex32(&v, "--key-file"));
                match parsed {
                    Ok(k) => cfg.key = Some(k),
                    Err(e) => {
                        eprintln!("aether-cook error: {e}");
                        return Err(2);
                    }
                }
            }
            "--name" if allow_package => popts.name = Some(need!("--name", "a game name")),
            "--bin-dir" if allow_package => {
                popts.bin_dir = Some(PathBuf::from(need!("--bin-dir", "a directory")))
            }
            "--zip" if allow_package => popts.zip = true,
            "--encrypt" if allow_package => popts.encrypt = true,
            "--smoke" if allow_package => popts.smoke = true,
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
    cfg.input = input;
    cfg.output = output;
    cfg.compression = compression;
    let _ = texture_dim_explicit;
    Ok((cfg, popts))
}

// ---------------------------------------------------------------------------------------------
// Input discovery
// ---------------------------------------------------------------------------------------------

fn is_mesh_ext(ext: &str) -> bool {
    matches!(ext, "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "usd" | "usda" | "usdc")
}

fn is_texture_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "webp" | "exr" | "ktx2" | "basis")
}

fn is_aux_authoring_file(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".ink.json")
        || matches!(
            path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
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
                    if is_tool_dir(&p) {
                        continue;
                    }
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
        let asset_path =
            AssetRegistry::asset_path_from_sidecar(meta_path).unwrap_or_else(|| meta_path.clone());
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

    for (kind, group) in
        [("mesh", meshes), ("texture", textures), ("audio", audios), ("authoring", aux_files)]
    {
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
                records.push(ProvenanceAssetRecord::from_asset_meta(id, &rel, kind, None)?);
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

/// Directories the cooker never descends into (its own cache and VCS metadata).
fn is_tool_dir(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == ".aether" || n == ".git")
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
                if is_tool_dir(&p) {
                    continue;
                }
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
    // Deterministic order independent of directory iteration order.
    meshes.sort();
    textures.sort();
    audios.sort();
    aux_files.sort();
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

// ---------------------------------------------------------------------------------------------
// Source hashing (with a stat index so unchanged files are not even read)
// ---------------------------------------------------------------------------------------------

fn hash_file(path: &Path) -> Result<[u8; 32], String> {
    let mut f = fs::File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("read '{}': {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

fn mtime_ns(md: &fs::Metadata) -> u128 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

#[derive(Default)]
struct StatIndex {
    /// normalized path -> (size, mtime_ns, sha hex)
    entries: HashMap<String, (u64, u128, String)>,
    /// Wall clock (ns) when the index was written. Files modified within two seconds before it
    /// are not trusted: an edit that keeps size and mtime tick would otherwise go unnoticed.
    written_ns: u128,
}

impl StatIndex {
    fn load(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else { return Self::default() };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { return Self::default() };
        if v["version"] != COOKER_VERSION {
            return Self::default();
        }
        let mut idx = Self {
            written_ns: v["written_ns"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            ..Self::default()
        };
        if let Some(map) = v["files"].as_object() {
            for (k, e) in map {
                if let (Some(size), Some(m), Some(sha)) =
                    (e[0].as_u64(), e[1].as_str().and_then(|s| s.parse().ok()), e[2].as_str())
                {
                    idx.entries.insert(k.clone(), (size, m, sha.to_string()));
                }
            }
        }
        idx
    }

    fn trusted(&self, key: &str, size: u64, mtime: u128) -> Option<[u8; 32]> {
        let (s, m, sha) = self.entries.get(key)?;
        if *s != size || *m != mtime || mtime + 2_000_000_000 > self.written_ns {
            return None;
        }
        parse_hex32(sha, "stat index").ok()
    }

    fn save(path: &Path, files: &[(String, u64, u128, [u8; 32])]) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut map = serde_json::Map::new();
        for (k, size, m, sha) in files {
            map.insert(k.clone(), json!([size, m.to_string(), to_hex(sha)]));
        }
        let doc = json!({ "version": COOKER_VERSION, "written_ns": now.to_string(), "files": map });
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, serde_json::to_vec(&doc).unwrap_or_default());
    }
}

/// Files an asset references beyond itself (glTF buffers/images, OBJ materials and their maps).
fn referenced_files(path: &Path) -> Vec<PathBuf> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = Vec::new();
    match ext.as_str() {
        "gltf" => {
            if let Ok(bytes) = fs::read(path) {
                if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                    for section in ["buffers", "images"] {
                        for item in v[section].as_array().into_iter().flatten() {
                            if let Some(uri) = item["uri"].as_str() {
                                if !uri.starts_with("data:") {
                                    out.push(dir.join(uri.replace("%20", " ")));
                                }
                            }
                        }
                    }
                }
            }
        }
        "obj" => {
            if let Ok(text) = fs::read_to_string(path) {
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("mtllib ") {
                        let mtl = dir.join(rest.trim());
                        if let Ok(mtl_text) = fs::read_to_string(&mtl) {
                            for l in mtl_text.lines() {
                                let l = l.trim();
                                if l.starts_with("map_") || l.starts_with("bump ") {
                                    if let Some(f) = l.split_whitespace().last() {
                                        out.push(mtl.parent().unwrap_or(dir).join(f));
                                    }
                                }
                            }
                        }
                        out.push(mtl);
                    }
                }
            }
        }
        _ => {}
    }
    out.retain(|p| p.is_file());
    out.sort();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------------------------
// Cooked asset container (what the derived-data cache stores)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Mesh,
    Texture,
    Audio,
    Scene,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Texture => "texture",
            Self::Audio => "audio",
            Self::Scene => "scene",
        }
    }
}

struct Job {
    kind: Kind,
    path: PathBuf,
    stem: String,
    size: u64,
    key: [u8; 32],
}

#[derive(Clone, Debug, PartialEq)]
struct CookedEntry {
    prefix: String,
    stem: String,
    ext: String,
    data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
struct CookedAsset {
    entries: Vec<CookedEntry>,
    meta: Value,
}

fn put_u32(out: &mut Vec<u8>, v: usize) {
    out.extend_from_slice(&(v as u32).to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

impl CookedAsset {
    fn encode(&self) -> Vec<u8> {
        let total: usize = self.entries.iter().map(|e| e.data.len() + 64).sum();
        let mut out = Vec::with_capacity(total + 256);
        out.extend_from_slice(b"ACA1");
        put_u32(&mut out, self.entries.len());
        for e in &self.entries {
            put_str(&mut out, &e.prefix);
            put_str(&mut out, &e.stem);
            put_str(&mut out, &e.ext);
            out.extend_from_slice(&(e.data.len() as u64).to_le_bytes());
            out.extend_from_slice(&e.data);
        }
        put_str(&mut out, &self.meta.to_string());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        struct Cur<'a>(&'a [u8], usize);
        impl<'a> Cur<'a> {
            fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
                let end = self.1.checked_add(n).filter(|e| *e <= self.0.len()).ok_or("truncated cache blob")?;
                let s = &self.0[self.1..end];
                self.1 = end;
                Ok(s)
            }
            fn u32(&mut self) -> Result<usize, String> {
                Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")) as usize)
            }
            fn string(&mut self) -> Result<String, String> {
                let n = self.u32()?;
                String::from_utf8(self.take(n)?.to_vec()).map_err(|e| e.to_string())
            }
        }
        let mut c = Cur(bytes, 0);
        if c.take(4)? != b"ACA1" {
            return Err("bad cache blob magic".to_string());
        }
        let n = c.u32()?;
        let mut entries = Vec::with_capacity(n.min(4096));
        for _ in 0..n {
            let prefix = c.string()?;
            let stem = c.string()?;
            let ext = c.string()?;
            let len = u64::from_le_bytes(c.take(8)?.try_into().expect("8 bytes")) as usize;
            entries.push(CookedEntry { prefix, stem, ext, data: c.take(len)?.to_vec() });
        }
        let meta = serde_json::from_str(&c.string()?).map_err(|e| e.to_string())?;
        Ok(Self { entries, meta })
    }
}

// ---------------------------------------------------------------------------------------------
// Per-kind cooking
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
fn pad_to_multiple_of_4_rgba8(w: u32, h: u32, rgba: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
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

/// `--texture-format` choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormatChoice {
    Auto,
    Bc,
    Bc1,
    Bc7,
    Astc(u8, u8),
    Etc2,
}

fn parse_texture_format(v: &str) -> Result<FormatChoice, String> {
    let l = v.trim().to_ascii_lowercase();
    match l.as_str() {
        "auto" => Ok(FormatChoice::Auto),
        "bc" => Ok(FormatChoice::Bc),
        "bc1" => Ok(FormatChoice::Bc1),
        "bc7" => Ok(FormatChoice::Bc7),
        "etc2" => Ok(FormatChoice::Etc2),
        _ => match TexFormat::from_ext(&l) {
            Some(TexFormat::Astc { bx, by }) => Ok(FormatChoice::Astc(bx, by)),
            _ => Err(format!("invalid --texture-format '{v}' (auto, bc, bc1, bc7, astc4x4, astc6x6, astc8x8, ...)")),
        },
    }
}

/// The block format for one texture. Normals get the two-channel format of the family.
fn pick_format(cfg: &CookCliConfig, target: &TargetSpec, normal: bool, wants_bc1: bool) -> Result<TexFormat, String> {
    let choice = match parse_texture_format(&cfg.texture_format)? {
        FormatChoice::Auto if target.astc => FormatChoice::Astc(6, 6),
        FormatChoice::Auto if target.etc2 => FormatChoice::Etc2,
        FormatChoice::Auto if wants_bc1 => FormatChoice::Bc1,
        FormatChoice::Auto | FormatChoice::Bc | FormatChoice::Bc7 => FormatChoice::Bc7,
        other => other,
    };
    Ok(match (choice, normal) {
        // Normals: BC5 (BC family) or luminance+alpha ASTC always at 4x4 for the best precision.
        (FormatChoice::Astc(..), true) => TexFormat::AstcNormal { bx: 4, by: 4 },
        (FormatChoice::Etc2, true) => TexFormat::EacRg,
        (FormatChoice::Etc2, false) => TexFormat::Etc2Rgba,
        (FormatChoice::Astc(bx, by), false) => TexFormat::Astc { bx, by },
        (_, true) => TexFormat::Bc5,
        (FormatChoice::Bc1, false) => TexFormat::Bc1,
        _ => TexFormat::Bc7,
    })
}

/// Block-compress one mip level, splitting block rows across threads. Blocks are independent, so
/// a band of whole block rows encodes to exactly the bytes a single call would.
/// ETC2 RGBA8 carries an alpha plane; opaque images use the half-size RGB8 form.
fn opaque_downgrade(fmt: TexFormat, rgba: &[u8]) -> TexFormat {
    #[allow(clippy::chunks_exact_to_as_chunks)]
    if fmt == TexFormat::Etc2Rgba && rgba.chunks_exact(4).all(|p| p[3] == 255) {
        TexFormat::Etc2Rgb
    } else {
        fmt
    }
}

fn compress_level(fmt: TexFormat, quality: TexQuality, w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    const BAND_ROWS: usize = 96; // texels; a multiple of every block height used (4, 6, 8, 12)
    // Benchmark baseline only: the pre-wp/tex mode-6-only encoder (`AETHER_COOK_LEGACY_BC7=1`).
    let legacy = fmt == TexFormat::Bc7 && std::env::var_os("AETHER_COOK_LEGACY_BC7").is_some();
    let enc = |bw: u32, bh: u32, d: &[u8]| {
        if legacy {
            aether_render::asset_cook::compress_rgba_to_bc7_mode6(bw, bh, d)
        } else {
            tex_codec::encode_level(fmt, quality, bw, bh, d)
        }
    };
    let row_bytes = (w as usize) * 4;
    if (h as usize) <= BAND_ROWS * 2 {
        return enc(w, h, rgba);
    }
    let bands: Vec<Vec<u8>> = rgba
        .par_chunks(row_bytes * BAND_ROWS)
        .map(|band| enc(w, (band.len() / row_bytes) as u32, band))
        .collect();
    bands.concat()
}

/// Rescale the XY of a mip level of a tangent-space normal map so the vector is unit length again
/// (box filtering shortens it).
fn renormalize_normal_level(rgba: &mut [u8]) {
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for p in rgba.chunks_exact_mut(4) {
        let x = f32::from(p[0]) / 127.5 - 1.0;
        let y = f32::from(p[1]) / 127.5 - 1.0;
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        let len = (x * x + y * y + z * z).sqrt().max(1e-6);
        p[0] = (((x / len) * 0.5 + 0.5) * 255.0 + 0.5) as u8;
        p[1] = (((y / len) * 0.5 + 0.5) * 255.0 + 0.5) as u8;
    }
}

/// Mip chain plus block encode of every level; levels run in parallel and big levels in bands.
fn encode_tex_mips(
    w: u32,
    h: u32,
    rgba: &[u8],
    is_srgb: bool,
    fmt: TexFormat,
    quality: TexQuality,
) -> Result<(Vec<u8>, usize), String> {
    let expected = (w as usize) * (h as usize) * 4;
    if w == 0 || h == 0 || rgba.len() < expected {
        return Err(format!("RGBA8 buffer truncated or empty ({w}x{h}, {} bytes)", rgba.len()));
    }
    let mut mips = generate_mip_chain_rgba8(w, h, &rgba[..expected], is_srgb);
    if fmt.is_normal() {
        for (_, _, d) in mips.iter_mut().skip(1) {
            renormalize_normal_level(d);
        }
    }
    let encoded: Vec<(u32, u32, Vec<u8>)> = mips
        .into_par_iter()
        .map(|(mw, mh, d)| (mw, mh, compress_level(fmt, quality, mw, mh, &d)))
        .collect();
    let levels: Vec<(u32, u32, std::borrow::Cow<'_, [u8]>)> =
        encoded.iter().map(|(mw, mh, d)| (*mw, *mh, std::borrow::Cow::Borrowed(d.as_slice()))).collect();
    let count = levels.len();
    Ok((tex_codec::pack_mip_blob(&levels), count))
}

/// Halve (2x2 box) until both edges fit `cap`. Only used when a platform's budget is smaller
/// than the source.
fn downscale_to_cap(mut w: u32, mut h: u32, mut rgba: Vec<u8>, cap: u32) -> (u32, u32, Vec<u8>) {
    while cap > 0 && (w > cap || h > cap) && w > 1 && h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
        out.par_chunks_mut((nw as usize) * 4).enumerate().for_each(|(y, row)| {
            let y0 = (y as u32 * 2).min(h - 1) as usize;
            let y1 = (y as u32 * 2 + 1).min(h - 1) as usize;
            for x in 0..nw as usize {
                let x0 = (x as u32 * 2).min(w - 1) as usize;
                let x1 = (x as u32 * 2 + 1).min(w - 1) as usize;
                for c in 0..4 {
                    let s = |yy: usize, xx: usize| u32::from(rgba[(yy * w as usize + xx) * 4 + c]);
                    row[x * 4 + c] = ((s(y0, x0) + s(y0, x1) + s(y1, x0) + s(y1, x1) + 2) / 4) as u8;
                }
            }
        });
        rgba = out;
        w = nw;
        h = nh;
    }
    (w, h, rgba)
}

fn serialize_lod_blob(lod: &aether_render::CookedMeshLod) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + lod.positions.len() * 32 + lod.indices.len() * 4);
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

/// Collision-only geometry for the server target: positions and indices of the full-resolution
/// mesh, nothing the renderer would want.
fn serialize_collision_blob(positions: &[[f32; 3]], indices: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + positions.len() * 12 + indices.len() * 4);
    out.extend_from_slice(b"ACOL");
    out.extend_from_slice(&(positions.len() as u32).to_le_bytes());
    out.extend_from_slice(&(indices.len() as u32).to_le_bytes());
    for p in positions {
        for f in p {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    for i in indices {
        out.extend_from_slice(&i.to_le_bytes());
    }
    out
}

fn cook_mesh(job: &Job, cfg: &CookCliConfig, target: &TargetSpec) -> Result<CookedAsset, String> {
    let opts = ImportOptions { max_texture_dim: cfg.texture_dim, ..Default::default() };
    let scene = import_asset(&job.path, &opts)?;
    let mut entries = Vec::new();
    let mut part_lod_counts = Vec::new();
    let mut tex_meta = Vec::new();
    for (pidx, part) in scene.parts.iter().enumerate() {
        let positions: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.position).collect();
        if target.server {
            entries.push(CookedEntry {
                prefix: "collision".to_string(),
                stem: format!("{}_p{pidx}", job.stem),
                ext: "acol".to_string(),
                data: serialize_collision_blob(&positions, &part.mesh.indices),
            });
            part_lod_counts.push(vec![part.mesh.indices.len() / 3]);
            continue;
        }
        let normals: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.normal).collect();
        let lods =
            cook_mesh_lods(&positions, &normals, &part.texcoords, &part.mesh.indices, &cfg.lods);
        part_lod_counts.push(lods.iter().map(|l| l.triangle_count).collect::<Vec<_>>());
        for (lidx, lod) in lods.iter().enumerate() {
            entries.push(CookedEntry {
                prefix: "meshes".to_string(),
                stem: format!("{}_p{pidx}_lod{lidx}", job.stem),
                ext: "alod".to_string(),
                data: serialize_lod_blob(lod),
            });
        }
    }
    if !target.server {
        for (img_idx, img) in scene.images.iter().enumerate() {
            let is_linear = scene.parts.iter().any(|p| {
                p.metallic_roughness == Some(img_idx)
                    || p.normal == Some(img_idx)
                    || p.occlusion == Some(img_idx)
            });
            let (w, h, rgba) =
                downscale_to_cap(img.width, img.height, img.rgba.clone(), target.max_texture_dim);
            let is_normal = scene.parts.iter().any(|p| p.normal == Some(img_idx));
            let fmt = opaque_downgrade(pick_format(cfg, target, is_normal, false)?, &rgba);
            let (blob, mips) = encode_tex_mips(w, h, &rgba, !is_linear, fmt, cfg.texture_quality)?;
            tex_meta.push(json!({
                "entry_idx": entries.len(),
                "width": w,
                "height": h,
                "mips": mips,
                "srgb": !is_linear,
                "format": fmt.ext(),
            }));
            entries.push(CookedEntry {
                prefix: "textures".to_string(),
                stem: format!("{}_tex{img_idx}", job.stem),
                ext: fmt.ext(),
                data: blob,
            });
        }
    }
    Ok(CookedAsset {
        entries,
        meta: json!({
            "parts": scene.parts.len(),
            "base_triangles": scene.total_triangles,
            "lod_triangles": part_lod_counts,
            "textures": tex_meta,
        }),
    })
}

/// True when the file stem names a tangent-space normal map (`_n`, `normal`, `nrm`, `nor`).
fn is_normal_stem(lower_stem: &str) -> bool {
    lower_stem.split(['_', '-', '.']).any(|tok| matches!(tok, "n" | "normal" | "normals" | "nrm" | "nor" | "norm"))
}

/// VkFormat values of block formats a KTX2 can carry, with the cooked format and sRGB flag.
fn ktx2_vk_format(vk: u32) -> Option<(TexFormat, bool)> {
    let astc = |bx: u8, by: u8, srgb: bool| Some((TexFormat::Astc { bx, by }, srgb));
    match vk {
        131 | 133 => Some((TexFormat::Bc1, false)),
        132 | 134 => Some((TexFormat::Bc1, true)),
        139 => Some((TexFormat::Bc4, false)),
        141 => Some((TexFormat::Bc5, false)),
        145 => Some((TexFormat::Bc7, false)),
        146 => Some((TexFormat::Bc7, true)),
        147 => Some((TexFormat::Etc2Rgb, false)),
        148 => Some((TexFormat::Etc2Rgb, true)),
        151 => Some((TexFormat::Etc2Rgba, false)),
        152 => Some((TexFormat::Etc2Rgba, true)),
        153 => Some((TexFormat::EacR, false)),
        155 => Some((TexFormat::EacRg, false)),
        157 => astc(4, 4, false),
        158 => astc(4, 4, true),
        159 => astc(5, 4, false),
        160 => astc(5, 4, true),
        161 => astc(5, 5, false),
        162 => astc(5, 5, true),
        163 => astc(6, 5, false),
        164 => astc(6, 5, true),
        165 => astc(6, 6, false),
        166 => astc(6, 6, true),
        167 => astc(8, 5, false),
        168 => astc(8, 5, true),
        169 => astc(8, 6, false),
        170 => astc(8, 6, true),
        171 => astc(8, 8, false),
        172 => astc(8, 8, true),
        _ => None,
    }
}

/// Repack an already block-compressed KTX2 (BCn or ASTC, uncompressed levels, 2D, one face) as a
/// cooked texture without re-encoding. `None` means "not eligible": the caller decodes and encodes
/// as usual (wrong family for the target, supercompressed, cube/array/3D, unknown format).
fn ktx2_passthrough(job: &Job, target: &TargetSpec) -> Result<Option<CookedAsset>, String> {
    let bytes = fs::read(&job.path).map_err(|e| format!("read '{}': {e}", job.path.display()))?;
    let Ok(reader) = ktx2::Reader::new(&bytes) else { return Ok(None) };
    let h = reader.header();
    if h.supercompression_scheme.is_some()
        || h.face_count > 1
        || h.layer_count > 1
        || h.pixel_depth > 1
        || h.pixel_height == 0
        || h.pixel_width == 0
    {
        return Ok(None);
    }
    let Some((fmt, srgb)) = h.format.and_then(|f| ktx2_vk_format(f.value())) else { return Ok(None) };
    let is_astc = matches!(fmt, TexFormat::Astc { .. });
    let is_etc = matches!(fmt, TexFormat::Etc2Rgb | TexFormat::Etc2Rgba | TexFormat::EacR | TexFormat::EacRg);
    if is_astc != target.astc || is_etc != target.etc2 {
        return Ok(None);
    }
    let levels: Vec<&[u8]> = reader.levels().map(|l| l.data).collect();
    if levels.is_empty() {
        return Ok(None);
    }
    let (mut w, mut hgt) = (h.pixel_width, h.pixel_height);
    let mut kept: Vec<(u32, u32, &[u8])> = Vec::new();
    let mut skipped = 0usize;
    for (i, data) in levels.iter().enumerate() {
        let (lw, lh) = ((w >> i).max(1), (hgt >> i).max(1));
        if data.len() != fmt.level_bytes(lw, lh) {
            return Ok(None);
        }
        // Honour the platform's texture budget by dropping the largest levels.
        let over = target.max_texture_dim > 0 && (lw > target.max_texture_dim || lh > target.max_texture_dim);
        if over && i + 1 < levels.len() {
            skipped += 1;
            continue;
        }
        kept.push((lw, lh, data));
    }
    w = kept[0].0;
    hgt = kept[0].1;
    let cow: Vec<(u32, u32, std::borrow::Cow<'_, [u8]>)> =
        kept.iter().map(|(lw, lh, d)| (*lw, *lh, std::borrow::Cow::Borrowed(*d))).collect();
    Ok(Some(CookedAsset {
        entries: vec![CookedEntry {
            prefix: "textures".to_string(),
            stem: job.stem.clone(),
            ext: fmt.ext(),
            data: tex_codec::pack_mip_blob(&cow),
        }],
        meta: json!({
            "width": w, "height": hgt, "mips": kept.len(), "srgb": srgb,
            "format": fmt.ext(), "passthrough": true, "dropped_levels": skipped,
        }),
    }))
}

fn cook_texture(job: &Job, cfg: &CookCliConfig, target: &TargetSpec) -> Result<CookedAsset, String> {
    if job.path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("ktx2")) {
        if let Some(asset) = ktx2_passthrough(job, target)? {
            return Ok(asset);
        }
    }
    let img = decode_image_file(&job.path)?;
    let lower_stem = job.stem.to_ascii_lowercase();
    let is_normal = is_normal_stem(&lower_stem);
    let is_linear = is_normal
        || is_linear_only_stem(&lower_stem)
        || lower_stem.split(['_', '-', '.']).any(|tok| matches!(tok, "n" | "ao" | "occlusion"));
    let wants_bc1 = lower_stem.split(['_', '-', '.']).any(|tok| tok == "bc1");
    let fmt = pick_format(cfg, target, is_normal, wants_bc1)?;
    let (w, h, rgba) = downscale_to_cap(img.width, img.height, img.rgba, target.max_texture_dim);
    let fmt = opaque_downgrade(fmt, &rgba);
    let (blob, mips) = encode_tex_mips(w, h, &rgba, !is_linear, fmt, cfg.texture_quality)?;
    Ok(CookedAsset {
        entries: vec![CookedEntry {
            prefix: "textures".to_string(),
            stem: job.stem.clone(),
            ext: fmt.ext(),
            data: blob,
        }],
        meta: json!({ "width": w, "height": h, "mips": mips, "srgb": !is_linear, "format": fmt.ext() }),
    })
}

fn cook_audio(job: &Job) -> Result<CookedAsset, String> {
    let (asset, raw_bytes) = decode_audio_file(&job.path)?;
    let cooked = cook_audio_bytes(
        &asset.name,
        Some(&raw_bytes),
        asset.format.as_str(),
        &asset.samples,
        asset.sample_rate,
        asset.channels,
    )?;
    let stem = cooked
        .entry_name
        .trim_start_matches("audio/")
        .trim_end_matches(".wav")
        .to_string();
    Ok(CookedAsset {
        meta: json!({
            "sample_rate": cooked.sample_rate,
            "channels": cooked.channels,
            "lufs_estimated": cooked.lufs_estimated,
            "bytes": cooked.bytes.len(),
        }),
        entries: vec![CookedEntry {
            prefix: "audio".to_string(),
            stem,
            ext: "wav".to_string(),
            data: cooked.bytes,
        }],
    })
}

fn cook_scene(job: &Job) -> Result<CookedAsset, String> {
    let data = fs::read(&job.path).map_err(|e| format!("read '{}': {e}", job.path.display()))?;
    Ok(CookedAsset {
        entries: vec![CookedEntry {
            prefix: String::new(),
            stem: "scene".to_string(),
            ext: "aether".to_string(),
            data,
        }],
        meta: json!({}),
    })
}

fn cook_job(job: &Job, cfg: &CookCliConfig, target: &TargetSpec) -> Result<CookedAsset, String> {
    match job.kind {
        Kind::Mesh => cook_mesh(job, cfg, target),
        Kind::Texture => cook_texture(job, cfg, target),
        Kind::Audio => cook_audio(job),
        Kind::Scene => cook_scene(job),
    }
}

// ---------------------------------------------------------------------------------------------
// The cook
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Timers {
    cook_ns: AtomicU64,
    ddc_read_ns: AtomicU64,
    ddc_write_ns: AtomicU64,
    prepare_ns: AtomicU64,
    cooked_assets: AtomicU64,
    cache_hit_assets: AtomicU64,
    cooked_bytes_in: AtomicU64,
}

fn ms(ns: u64) -> f64 {
    (ns as f64) / 1.0e6
}

fn add_ns(counter: &AtomicU64, start: Instant) {
    counter.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

fn unique_name(used: &mut HashSet<String>, prefix: &str, stem: &str, ext: &str) -> String {
    let join = |s: &str| {
        if prefix.is_empty() {
            format!("{}.{ext}", sanitize_entry(s))
        } else {
            format!("{prefix}/{}.{ext}", sanitize_entry(s))
        }
    };
    let base = join(stem);
    if used.insert(base.clone()) {
        return base;
    }
    let mut idx = 1usize;
    loop {
        let cand = join(&format!("{stem}_{idx}"));
        if used.insert(cand.clone()) {
            return cand;
        }
        idx += 1;
    }
}

fn build_key(parts: &[&[u8]]) -> [u8; 32] {
    derive_key(parts)
}

/// The import-side inputs of a DDC key: everything that is not the source bytes. No paths.
///
/// SWAP POINT: when `cloud/import-presets` lands, `AssetMeta` becomes the `.aether.meta` type and
/// this function becomes its `derived_key(&AssetMeta, &[u8]) -> [u8; 32]`; the call site in
/// `run_cook` is the only caller. The inputs keep the same shape: settings hash + source hash +
/// importer version.
struct AssetMeta<'a> {
    importer_version: &'a str,
    /// Ordered `(name, value)` import/cook settings (target, kind, texture cap, LODs, tools, ...).
    settings: Vec<(&'a str, &'a str)>,
}

/// `source_sha` is the content hash of the source bytes (already computed by the stat index) and
/// `dep_sha` the concatenated hashes of files the source references.
fn derived_key(meta: &AssetMeta<'_>, source_sha: &[u8; 32], dep_sha: &[u8]) -> [u8; 32] {
    let mut settings = Vec::new();
    for (k, v) in &meta.settings {
        settings.extend_from_slice(&(k.len() as u32).to_le_bytes());
        settings.extend_from_slice(k.as_bytes());
        settings.extend_from_slice(&(v.len() as u32).to_le_bytes());
        settings.extend_from_slice(v.as_bytes());
    }
    let settings_hash = sha256(&settings);
    build_key(&[meta.importer_version.as_bytes(), &settings_hash, source_sha, dep_sha])
}

fn run_cook(cfg: &CookCliConfig) -> Result<Value, String> {
    let t_total = Instant::now();
    if !cfg.input.exists() {
        return Err(format!("input path '{}' does not exist", cfg.input.display()));
    }
    if cfg.output.exists() && cfg.output.is_file() {
        return Err(format!(
            "output path '{}' is an existing regular file, expected a directory",
            cfg.output.display()
        ));
    }
    let target = resolve_target(&cfg.target)?;
    if !cfg.ffmpeg {
        // Keep cooks independent of what is installed; see asset_cook::try_ffmpeg_loudnorm_wav.
        std::env::set_var("AETHER_COOK_FFMPEG", "0");
    }
    if let Some(n) = cfg.threads {
        // First configuration wins; later calls in the same process (tests) keep the pool.
        let _ = rayon::ThreadPoolBuilder::new().num_threads(n).build_global();
    }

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

    // ---- stage 1: walk ----
    let t_walk = Instant::now();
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
    let prov_bytes = match &provenance_manifest {
        Some(pm) => Some(format!("{}\n", pm.to_json_pretty()?).into_bytes()),
        None => None,
    };
    // A server never reads textures or audio: do not even hash or decode them.
    let mut kinded: Vec<(Kind, PathBuf)> = Vec::new();
    kinded.extend(meshes.iter().cloned().map(|p| (Kind::Mesh, p)));
    if !target.server {
        kinded.extend(textures.iter().cloned().map(|p| (Kind::Texture, p)));
        kinded.extend(audios.iter().cloned().map(|p| (Kind::Audio, p)));
    }
    if let Some(scene) = &cfg.scene {
        kinded.push((Kind::Scene, scene.clone()));
    }
    let stripped_assets = if target.server { textures.len() + audios.len() } else { 0 };
    let walk_ms = t_walk.elapsed().as_secs_f64() * 1e3;

    fs::create_dir_all(&cfg.output).map_err(|e| {
        format!("failed to create output directory '{}': {e}", cfg.output.display())
    })?;

    // ---- stage 2: hash sources (stat index first) ----
    let t_hash = Instant::now();
    let cache_root = if cfg.no_cache {
        None
    } else {
        Some(cfg.cache_dir.clone().unwrap_or_else(|| {
            std::env::var_os("AETHER_DDC_DIR").map(PathBuf::from).unwrap_or_else(|| {
                let base = if cfg.input.is_dir() {
                    cfg.input.clone()
                } else {
                    cfg.input.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
                };
                base.join(".aether").join("ddc")
            })
        }))
    };
    let ddc = match &cache_root {
        Some(root) => Some(
            Ddc::open(root, cfg.cache_mb.saturating_mul(1 << 20))
                .map_err(|e| format!("open derived-data cache '{}': {e}", root.display()))?,
        ),
        None => None,
    };
    let stat_path = cache_root.as_ref().map(|r| r.join("stat_index.json"));
    let stat_index = stat_path.as_deref().map(StatIndex::load).unwrap_or_default();

    // Every file whose bytes can change a result: the asset plus what it references.
    struct Hashed {
        norm: String,
        size: u64,
        mtime: u128,
        sha: [u8; 32],
        reread: bool,
    }
    let hash_one = |p: &Path| -> Result<Hashed, String> {
        let md = fs::metadata(p).map_err(|e| format!("stat '{}': {e}", p.display()))?;
        let norm = normalize_prov_key(p);
        let (size, mtime) = (md.len(), mtime_ns(&md));
        match stat_index.trusted(&norm, size, mtime) {
            Some(sha) => Ok(Hashed { norm, size, mtime, sha, reread: false }),
            None => Ok(Hashed { norm, size, mtime, sha: hash_file(p)?, reread: true }),
        }
    };
    let per_job: Vec<Result<(Vec<Hashed>, Hashed), String>> = kinded
        .par_iter()
        .map(|(_, path)| {
            let main = hash_one(path)?;
            let deps = referenced_files(path)
                .iter()
                .map(|d| hash_one(d))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((deps, main))
        })
        .collect();
    let mut hashed_files: Vec<(String, u64, u128, [u8; 32])> = Vec::new();
    let mut files_reread = 0usize;
    let mut jobs: Vec<Job> = Vec::new();
    let target_name = target.canonical.as_str();
    let effective_dim = cfg.texture_dim.to_string();
    let lods_key = format!("{:?}", cfg.lods);
    let tool_key = if cfg.ffmpeg { "ffmpeg" } else { "pure" };
    let tex_quality_key = cfg.texture_quality.name();
    let tex_format_key = cfg.texture_format.as_str();
    for ((kind, path), res) in kinded.iter().zip(per_job) {
        let (deps, main) = match res {
            Ok(v) => v,
            Err(e) => {
                if cfg.strict || kinded.len() == 1 {
                    return Err(e);
                }
                continue;
            }
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(kind.tag()).to_string();
        let mut dep_bytes: Vec<u8> = Vec::new();
        for d in &deps {
            dep_bytes.extend_from_slice(&d.sha);
        }
        let stem_lc = stem.to_ascii_lowercase(); // texture colour space is stem-derived
        let key = derived_key(
            &AssetMeta {
                importer_version: COOKER_VERSION,
                settings: vec![
                    ("target", target_name),
                    ("kind", kind.tag()),
                    ("dim", effective_dim.as_str()),
                    ("lods", lods_key.as_str()),
                    ("tools", tool_key),
                    ("stem", stem_lc.as_str()),
                    ("tex_codec", tex_codec::ENCODER_VERSION),
                    ("tex_quality", tex_quality_key),
                    ("tex_format", tex_format_key),
                ],
            },
            &main.sha,
            &dep_bytes,
        );
        let size = main.size + deps.iter().map(|d| d.size).sum::<u64>();
        for h in deps.into_iter().chain(std::iter::once(main)) {
            if h.reread {
                files_reread += 1;
            }
            hashed_files.push((h.norm, h.size, h.mtime, h.sha));
        }
        jobs.push(Job { kind: *kind, path: path.clone(), stem, size, key });
    }
    let input_bytes: u64 = jobs.iter().map(|j| j.size).sum();
    let hash_ms = t_hash.elapsed().as_secs_f64() * 1e3;

    // ---- warm shortcut: identical build key and an intact pak means nothing to do ----
    let apak_path = cfg.output.join("cooked.apak");
    let manifest_path = cfg.output.join("cook_manifest.json");
    let state_path = cfg.output.join("cook_state.json");
    let compression = cfg.compression.unwrap_or_else(|| cfg.config.default_compression());
    let key_fp = cfg.key.map(|k| to_hex(&sha256(&k)[..8])).unwrap_or_default();
    let mut job_keys: Vec<u8> = Vec::new();
    for j in &jobs {
        job_keys.extend_from_slice(j.path.to_string_lossy().replace('\\', "/").as_bytes());
        job_keys.push(0);
        job_keys.extend_from_slice(&j.key);
    }
    let atlas_key = format!("{:?}|{}", cfg.pack_atlas, cfg.texture_dim);
    let scene_name_key = cfg.scene.as_ref().map(|_| "scene").unwrap_or("");
    let overall_key = to_hex(&build_key(&[
        COOKER_VERSION.as_bytes(),
        &job_keys,
        format!("{compression:?}|{}|{}", cfg.config.name(), target.canonical).as_bytes(),
        key_fp.as_bytes(),
        atlas_key.as_bytes(),
        scene_name_key.as_bytes(),
        prov_bytes.as_deref().unwrap_or(&[]),
        &[u8::from(cfg.validate_orm)],
    ]));
    if !cfg.force {
        if let Ok(state) = fs::read(&state_path) {
            if let Ok(state) = serde_json::from_slice::<Value>(&state) {
                let intact = state["overall_key"] == overall_key.as_str()
                    && fs::metadata(&apak_path).map(|m| m.len()).ok() == state["summary"]["apak_bytes"].as_u64()
                    && manifest_path.is_file()
                    && (prov_bytes.is_none() || cfg.output.join("provenance_manifest.json").is_file());
                if intact {
                    if let Some(sp) = stat_path.as_deref() {
                        StatIndex::save(sp, &hashed_files);
                    }
                    let mut summary = state["summary"].clone();
                    summary["warm_skip"] = Value::Bool(true);
                    summary["timings_ms"] = json!({
                        "walk": walk_ms, "hash": hash_ms, "total": t_total.elapsed().as_secs_f64() * 1e3,
                    });
                    summary["throughput"] = throughput(input_bytes, t_total.elapsed().as_secs_f64());
                    // Same keys as a full run, so callers can always read `assets_cooked`.
                    summary["cache"] = json!({
                        "files_rehashed": files_reread,
                        "assets": jobs.len(),
                        "assets_cooked": 0,
                        "assets_from_cache": jobs.len(),
                    });
                    return Ok(summary);
                }
            }
        }
    }

    // ---- stages 3-5: cook (parallel) -> assemble -> write ----
    let timers = Timers::default();
    let wopts = WriterOptions { compression, key: cfg.key, ..Default::default() };
    let tmp_pak = cfg.output.join("cooked.apak.tmp");
    let mut writer = PakWriter::create(&tmp_pak, wopts.clone())?;
    let mut used_entries: HashSet<String> = HashSet::new();
    let mut mesh_reports = Vec::new();
    let mut texture_reports = Vec::new();
    let mut audio_reports = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let t_pipeline = Instant::now();
    let mut write_ns = 0u64;
    let mut fatal: Option<String> = None;

    let n_jobs = jobs.len();
    let prep_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(rayon::current_num_threads().max(1))
        .build()
        .map_err(|e| format!("prepare pool: {e}"))?;
    let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, Result<CookedAsset, String>)>(
        rayon::current_num_threads().max(2) * 2,
    );
    std::thread::scope(|scope| {
        let jobs_ref = &jobs;
        let timers_ref = &timers;
        let ddc_ref = ddc.as_ref();
        let target_ref = &target;
        scope.spawn(move || {
            jobs_ref.par_iter().enumerate().for_each_with(tx, |tx, (i, job)| {
                let result = (|| -> Result<CookedAsset, String> {
                    if let Some(d) = ddc_ref {
                        let t = Instant::now();
                        let hit = d.get(&job.key).and_then(|b| CookedAsset::decode(&b).ok());
                        add_ns(&timers_ref.ddc_read_ns, t);
                        if let Some(asset) = hit {
                            timers_ref.cache_hit_assets.fetch_add(1, Ordering::Relaxed);
                            return Ok(asset);
                        }
                    }
                    let t = Instant::now();
                    let asset = cook_job(job, cfg, target_ref)
                        .map_err(|e| format!("{}: {e}", job.path.display()))?;
                    add_ns(&timers_ref.cook_ns, t);
                    timers_ref.cooked_assets.fetch_add(1, Ordering::Relaxed);
                    timers_ref.cooked_bytes_in.fetch_add(job.size, Ordering::Relaxed);
                    if let Some(d) = ddc_ref {
                        let t = Instant::now();
                        let _ = d.put(&job.key, &asset.encode());
                        add_ns(&timers_ref.ddc_write_ns, t);
                    }
                    Ok(asset)
                })();
                let _ = tx.send((i, result));
            });
        });

        let mut pending: BTreeMap<usize, Result<CookedAsset, String>> = BTreeMap::new();
        let mut next = 0usize;
        while next < n_jobs {
            let Ok((i, r)) = rx.recv() else { break };
            pending.insert(i, r);
            while let Some(r) = pending.remove(&next) {
                let job = &jobs[next];
                next += 1;
                if fatal.is_some() {
                    continue;
                }
                let asset = match r {
                    Ok(a) => a,
                    Err(e) => {
                        if cfg.strict || n_jobs == 1 {
                            fatal = Some(e);
                        } else {
                            errors.push(e);
                        }
                        continue;
                    }
                };
                // Names are assigned here, in sorted job order, so they are deterministic.
                let names: Vec<String> = asset
                    .entries
                    .iter()
                    .map(|e| unique_name(&mut used_entries, &e.prefix, &e.stem, &e.ext))
                    .collect();
                let t = Instant::now();
                // A private pool: the consumer must never wait on the global pool, whose workers
                // can all be parked on the bounded channel waiting for this very thread.
                let prepared: Vec<_> = prep_pool.install(|| {
                    asset
                        .entries
                        .par_iter()
                        .zip(names.par_iter())
                        .map(|(e, n)| prepare_entry(n, &e.data, &wopts))
                        .collect()
                });
                add_ns(&timers.prepare_ns, t);
                let t = Instant::now();
                for p in prepared {
                    match p.and_then(|p| writer.append(p)) {
                        Ok(()) => {}
                        Err(e) => {
                            fatal = Some(e);
                            break;
                        }
                    }
                }
                write_ns += t.elapsed().as_nanos() as u64;
                let source = job.path.display().to_string();
                match job.kind {
                    Kind::Mesh => {
                        for tm in asset.meta["textures"].as_array().into_iter().flatten() {
                            let idx = tm["entry_idx"].as_u64().unwrap_or(0) as usize;
                            texture_reports.push(json!({
                                "entry": names[idx],
                                "width": tm["width"],
                                "height": tm["height"],
                                "mips": tm["mips"],
                                "srgb": tm["srgb"],
                                "format": tm["format"],
                            }));
                        }
                        mesh_reports.push(json!({
                            "source": source,
                            "parts": asset.meta["parts"],
                            "base_triangles": asset.meta["base_triangles"],
                            "lod_triangles": asset.meta["lod_triangles"],
                        }));
                    }
                    Kind::Texture => texture_reports.push(json!({
                        "entry": names[0],
                        "source": source,
                        "width": asset.meta["width"],
                        "height": asset.meta["height"],
                        "mips": asset.meta["mips"],
                        "srgb": asset.meta["srgb"],
                        "format": asset.meta["format"],
                        "passthrough": asset.meta["passthrough"],
                    })),
                    Kind::Audio => audio_reports.push(json!({
                        "entry": names[0],
                        "source": source,
                        "sample_rate": asset.meta["sample_rate"],
                        "channels": asset.meta["channels"],
                        "lufs_estimated": asset.meta["lufs_estimated"],
                        "bytes": asset.meta["bytes"],
                    })),
                    Kind::Scene => {}
                }
            }
        }
        drop(rx); // unblock the producer if we stopped early
    });
    if let Some(e) = fatal {
        let _ = fs::remove_file(&tmp_pak);
        return Err(e);
    }
    let pipeline_ms = t_pipeline.elapsed().as_secs_f64() * 1e3;

    let atlas_report: Option<Value> = if let Some(ref atlas_name) = cfg.pack_atlas {
        let mut sprites = Vec::new();
        for tex_path in &textures {
            let decoded = decode_image_file(tex_path)?;
            let name = tex_path.file_stem().and_then(|s| s.to_str()).unwrap_or("sprite").to_string();
            sprites.push(AtlasSpriteInput {
                name,
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.rgba,
            });
        }
        let packed = pack_rgba_atlas(
            &sprites,
            AtlasPackConfig { max_dim: cfg.texture_dim.clamp(256, 4096), ..AtlasPackConfig::default() },
        )?;
        let safe_name = sanitize_entry(atlas_name);
        // The atlas packer targets the v1 writer; transplant its entries into the v3 pak.
        let mut legacy = ApakWriter::new();
        pack_atlas_into_apak(&mut legacy, &format!("atlases/{safe_name}"), &packed)?;
        let legacy_bytes = legacy.finish();
        let legacy_reader = ApakReader::open(&legacy_bytes)?;
        let mut legacy_names: Vec<&str> = legacy_reader.names().collect();
        legacy_names.sort_unstable();
        for n in legacy_names {
            if let Some(data) = legacy_reader.get(n)? {
                writer.add(n, data)?;
            }
        }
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
        "target_resolved": target.canonical,
        "server_build": target.server,
        "build_config": cfg.config.name(),
        "cooker_version": COOKER_VERSION,
        "texture_dim": cfg.texture_dim,
        "texture_cap": target.max_texture_dim,
        "lod_ratios": cfg.lods,
        "validate_orm": cfg.validate_orm,
        "orm_checked_files": orm_checked,
        "meshes_cooked": mesh_reports.len(),
        "textures_cooked": texture_reports.len(),
        "audio_cooked": audio_reports.len(),
        "stripped_for_server": stripped_assets,
        "atlas": atlas_report,
        "meshes": mesh_reports,
        "textures": texture_reports,
        "audio": audio_reports,
        "warnings": errors,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    writer.add("cook_manifest.json", &manifest_bytes)?;
    if let Some(bytes) = &prov_bytes {
        writer.add("provenance_manifest.json", bytes)?;
    }

    let t_fin = Instant::now();
    let summary_pak = writer.finish()?;
    let _ = fs::remove_file(&apak_path);
    fs::rename(&tmp_pak, &apak_path)
        .map_err(|e| format!("failed to move pak into place '{}': {e}", apak_path.display()))?;
    let finish_ms = t_fin.elapsed().as_secs_f64() * 1e3;

    // Round-trip check of what we just wrote (also proves the key and the TOC are right).
    let t_ver = Instant::now();
    let pak = Pak::open(&apak_path, cfg.key.as_ref())?;
    pak.verify_all()?;
    let verify_ms = t_ver.elapsed().as_secs_f64() * 1e3;

    fs::write(&manifest_path, &manifest_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;
    let prov_path = if let Some(bytes) = prov_bytes {
        let p = cfg.output.join("provenance_manifest.json");
        fs::write(&p, &bytes).map_err(|e| format!("failed to write '{}': {e}", p.display()))?;
        Some(p)
    } else {
        None
    };

    let trim = match &ddc {
        Some(d) => d.trim().ok(),
        None => None,
    };
    if let Some(sp) = stat_path.as_deref() {
        StatIndex::save(sp, &hashed_files);
    }

    let total_s = t_total.elapsed().as_secs_f64();
    let mut summary = json!({
        "ok": true,
        "apak_path": apak_path.display().to_string(),
        "apak_bytes": summary_pak.file_bytes,
        "apak_entries": summary_pak.entries,
        "apak_id": to_hex(&summary_pak.id),
        "apak_version": 3,
        "apak_encrypted": cfg.key.is_some(),
        "apak_raw_bytes": summary_pak.raw_bytes,
        "apak_stored_bytes": summary_pak.stored_bytes,
        "manifest_path": manifest_path.display().to_string(),
        "provenance_manifest_path": prov_path.map(|p| p.display().to_string()),
        "meshes_cooked": manifest["meshes_cooked"],
        "textures_cooked": manifest["textures_cooked"],
        "audio_cooked": manifest["audio_cooked"],
        "atlas": manifest["atlas"],
        "orm_checked_files": orm_checked,
        "target": target.canonical,
        "warm_skip": false,
    });
    summary["timings_ms"] = json!({
        "walk": walk_ms,
        "hash_sources": hash_ms,
        "pipeline_wall": pipeline_ms,
        "cook_cpu_sum": ms(timers.cook_ns.load(Ordering::Relaxed)),
        "ddc_read_cpu_sum": ms(timers.ddc_read_ns.load(Ordering::Relaxed)),
        "ddc_write_cpu_sum": ms(timers.ddc_write_ns.load(Ordering::Relaxed)),
        "pak_prepare_wall": ms(timers.prepare_ns.load(Ordering::Relaxed)),
        "pak_write_wall": ms(write_ns),
        "pak_finish": finish_ms,
        "verify": verify_ms,
        "total": total_s * 1e3,
    });
    summary["throughput"] = throughput(input_bytes, total_s);
    let (hits, misses, corrupt) = ddc
        .as_ref()
        .map(|d| {
            (
                d.counters.hits.load(Ordering::Relaxed),
                d.counters.misses.load(Ordering::Relaxed),
                d.counters.corrupt.load(Ordering::Relaxed),
            )
        })
        .unwrap_or((0, 0, 0));
    summary["cache"] = json!({
        "enabled": ddc.is_some(),
        "assets": jobs.len(),
        "assets_from_cache": timers.cache_hit_assets.load(Ordering::Relaxed),
        "assets_cooked": timers.cooked_assets.load(Ordering::Relaxed),
        "source_bytes_cooked": timers.cooked_bytes_in.load(Ordering::Relaxed),
        "ddc_hits": hits, "ddc_misses": misses, "ddc_corrupt": corrupt,
        "files_rehashed": files_reread,
        "evicted_blobs": trim.map(|t| t.blobs_evicted),
        "evicted_bytes": trim.map(|t| t.bytes_evicted),
        "bytes_after_trim": trim.map(|t| t.bytes_after),
    });

    let state = json!({ "overall_key": overall_key, "summary": summary });
    fs::write(&state_path, serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?)
        .map_err(|e| format!("failed to write '{}': {e}", state_path.display()))?;
    Ok(summary)
}

fn throughput(input_bytes: u64, secs: f64) -> Value {
    let mb = input_bytes as f64 / (1024.0 * 1024.0);
    json!({
        "input_mb": mb,
        "wall_s": secs,
        "mb_per_s": if secs > 0.0 { mb / secs } else { 0.0 },
    })
}

// ---------------------------------------------------------------------------------------------
// Subcommands
// ---------------------------------------------------------------------------------------------

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn key_from_args(args: &[String]) -> Result<Option<[u8; 32]>, String> {
    match flag_value(args, "--key-hex") {
        Some(h) => parse_hex32(&h, "--key-hex").map(Some),
        None => Ok(None),
    }
}

fn run_verify(args: &[String]) -> Result<Value, String> {
    let path = args.first().filter(|a| !a.starts_with("--")).ok_or("verify needs a pak path")?;
    let key = key_from_args(args)?;
    let mut stack = PakStack::new(Pak::open(Path::new(path), key.as_ref())?)?;
    let base_id = to_hex(&Pak::open(Path::new(path), key.as_ref())?.id());
    for (i, a) in args.iter().enumerate() {
        if a == "--patch" {
            let p = args.get(i + 1).ok_or("--patch needs a path")?;
            stack.mount(Pak::open(Path::new(p), key.as_ref())?)?;
        }
    }
    stack.verify_all()?;
    Ok(json!({ "ok": true, "layers": stack.layers(), "entries": stack.names().len(),
               "base_id": base_id, "encrypted": stack.is_encrypted() }))
}

fn run_patch(args: &[String]) -> Result<Value, String> {
    let base = flag_value(args, "--base").ok_or("patch needs --base")?;
    let new = flag_value(args, "--new").ok_or("patch needs --new")?;
    let out = flag_value(args, "--output").ok_or("patch needs --output")?;
    let key = key_from_args(args)?;
    let base_pak = Pak::open(Path::new(&base), key.as_ref())?;
    let base_id = base_pak.id();
    let stack = PakStack::new(base_pak)?;
    let new_pak = Pak::open(Path::new(&new), key.as_ref())?;
    let compression = match flag_value(args, "--compress").as_deref() {
        Some("none") => CompressionMode::None,
        _ => CompressionMode::Lz4,
    };
    let (summary, unchanged) = write_patch(
        &stack,
        &new_pak,
        Path::new(&out),
        base_id,
        WriterOptions { compression, key, ..Default::default() },
    )?;
    Ok(json!({
        "ok": true,
        "patch": out,
        "entries": summary.entries,
        "unchanged_skipped": unchanged,
        "patch_bytes": summary.file_bytes,
        "base_id": to_hex(&base_id),
        "patch_id": to_hex(&summary.id),
    }))
}

fn run_symbolicate(args: &[String]) -> Result<Value, String> {
    let report_path = flag_value(args, "--report").ok_or("symbolicate needs --report")?;
    let symbols = flag_value(args, "--symbols").ok_or("symbolicate needs --symbols")?;
    let report: Value = serde_json::from_slice(
        &fs::read(&report_path).map_err(|e| format!("read '{report_path}': {e}"))?,
    )
    .map_err(|e| format!("parse '{report_path}': {e}"))?;
    let (out, n) = aether_crash::symbolicate_report(&report, Path::new(&symbols))?;
    let out_path = flag_value(args, "--output")
        .unwrap_or_else(|| report_path.trim_end_matches(".json").to_string() + ".symbolicated.json");
    fs::write(&out_path, serde_json::to_vec_pretty(&out).map_err(|e| e.to_string())?)
        .map_err(|e| format!("write '{out_path}': {e}"))?;
    fs::write(
        out_path.trim_end_matches(".json").to_string() + ".txt",
        aether_crash::render_text(&out),
    )
    .map_err(|e| format!("write text report: {e}"))?;
    Ok(json!({ "ok": true, "frames_resolved": n, "output": out_path }))
}

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let sub = all.first().map(String::as_str).unwrap_or("");
    let result: Result<Value, String> = match sub {
        "package" => match parse_args(all.iter().skip(1).cloned(), true) {
            Ok((cfg, popts)) => package::run_package(&cfg, &popts),
            Err(code) => process::exit(code),
        },
        "patch" => run_patch(&all[1..]),
        "verify" => run_verify(&all[1..]),
        "symbolicate" => run_symbolicate(&all[1..]),
        "synth" => synth::run(&all[1..]),
        _ => match parse_args(all.iter().cloned(), false) {
            Ok((cfg, _)) => run_cook(&cfg),
            Err(code) => process::exit(code),
        },
    };
    match result {
        Ok(summary) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&summary).unwrap_or_else(|_| summary.to_string())
            );
        }
        Err(err) => {
            eprintln!("aether-cook error: {err}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
#[path = "aether_cook/tests.rs"]
mod tests;
