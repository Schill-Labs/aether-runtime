//! `aether-cook package`: cook, then assemble a runnable folder (and optional zip).
//!
//! The folder holds the player (or the dedicated server for `--target server`), the pak, the
//! title key when `--encrypt` is used, a launcher script, and `game_manifest.json` with the size
//! and SHA-256 of every file. Debug symbols never go in the game folder: they are collected into
//! a sibling `<name>-symbols/` folder (and zip) keyed by the executable's hash, which is what
//! the crash reporter's offline symbolication needs.
//!
//! The player binary is taken from `--bin-dir` (default: the folder holding `aether-cook`). Its
//! executable format must match the target (PE for Windows, ELF for Linux and Steam Deck, Mach-O
//! for macOS): a Windows build cannot be turned into a Linux package, and the packager says so
//! instead of copying the wrong file.

use super::{resolve_target, run_cook, CookCliConfig, PackageOpts};
use aether_pak::{random_key, sha256, to_hex};
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinFormat {
    Pe,
    Elf,
    MachO,
}

impl BinFormat {
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"MZ") {
            Some(Self::Pe)
        } else if bytes.starts_with(b"\x7fELF") {
            Some(Self::Elf)
        } else if bytes.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
            || bytes.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
            || bytes.starts_with(&[0xfe, 0xed, 0xfa, 0xcf])
        {
            Some(Self::MachO)
        } else {
            None
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Pe => "pe",
            Self::Elf => "elf",
            Self::MachO => "macho",
        }
    }
}

/// Which executable format a platform target needs (None for the server: any is fine).
fn required_format(target: &str) -> Result<Option<BinFormat>, String> {
    Ok(match target {
        "server" => None,
        "PcDx12Ultra" | "PcvrOpenXrUltra" => Some(BinFormat::Pe),
        "PcVulkanUltra" | "PcMinSpec" => Some(BinFormat::Elf),
        "MacAppleSilicon" => Some(BinFormat::MachO),
        other => {
            return Err(format!(
                "packaging for '{other}' is not implemented (supported: windows, linux, steam_deck, macos, server)"
            ))
        }
    })
}

// ---- zip (deflate, fixed timestamps so the output is reproducible) ----

pub struct ZipBuilder {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl ZipBuilder {
    pub fn new() -> Self {
        Self { out: Vec::new(), central: Vec::new(), count: 0 }
    }

    pub fn add(&mut self, name: &str, data: &[u8], unix_mode: u32) -> Result<(), String> {
        if data.len() as u64 >= u32::MAX as u64 / 2 || self.out.len() as u64 >= u32::MAX as u64 / 2 {
            return Err("zip64 is not supported: archive would exceed 2 GiB".to_string());
        }
        let mut crc = Crc::new();
        crc.update(data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::new(6));
        enc.write_all(data).map_err(|e| e.to_string())?;
        let deflated = enc.finish().map_err(|e| e.to_string())?;
        let (method, body): (u16, &[u8]) =
            if deflated.len() < data.len() { (8, &deflated) } else { (0, data) };
        let offset = self.out.len() as u32;
        let (time, date) = (0u16, 0x0021u16); // 1980-01-01
        let nb = name.as_bytes();
        // local header
        self.out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        for v in [20u16, 0, method, time, date] {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        self.out.extend_from_slice(&crc.sum().to_le_bytes());
        self.out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        self.out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(nb);
        self.out.extend_from_slice(body);
        // central directory record
        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        for v in [(3u16 << 8) | 20, 20, 0, method, time, date] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        c.extend_from_slice(&crc.sum().to_le_bytes());
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(&(data.len() as u32).to_le_bytes());
        c.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        for v in [0u16, 0, 0, 0] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        c.extend_from_slice(&((0o100000 | unix_mode) << 16).to_le_bytes());
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(nb);
        self.count = self.count.checked_add(1).ok_or("too many zip entries")?;
        Ok(())
    }

    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.out.len() as u32;
        let cd_len = self.central.len() as u32;
        self.out.extend_from_slice(&self.central);
        self.out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        for v in [0u16, 0, self.count, self.count] {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        self.out.extend_from_slice(&cd_len.to_le_bytes());
        self.out.extend_from_slice(&cd_offset.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out
    }
}

fn clean_name(raw: &str) -> String {
    let n: String = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    if n.is_empty() {
        "AetherGame".to_string()
    } else {
        n
    }
}

fn file_record(root: &Path, rel: &str) -> Result<Value, String> {
    let bytes = fs::read(root.join(rel)).map_err(|e| format!("read '{rel}': {e}"))?;
    Ok(json!({ "path": rel, "bytes": bytes.len(), "sha256": to_hex(&sha256(&bytes)) }))
}

/// Debug-symbol files that belong to `bin_stem` (cargo writes `aether_player.pdb`).
fn find_symbol_files(bin_dir: &Path, bin_stem: &str) -> Vec<PathBuf> {
    let underscored = bin_stem.replace('-', "_");
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(bin_dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let matches_stem = n.starts_with(bin_stem) || n.starts_with(&underscored);
            let is_sym = n.ends_with(".pdb") || n.ends_with(".dwp") || n.ends_with(".dSYM") || n.ends_with(".debug");
            if matches_stem && is_sym && e.path().is_file() {
                out.push(e.path());
            }
        }
    }
    out.sort();
    out
}

pub fn run_package(cfg: &CookCliConfig, popts: &PackageOpts) -> Result<Value, String> {
    let target = resolve_target(&cfg.target)?;
    let need_fmt = required_format(&target.canonical)?;
    let name = clean_name(popts.name.as_deref().unwrap_or("AetherGame"));
    let bin_stem = if target.server { "aether-server" } else { "aether-player" };

    let bin_dir = match &popts.bin_dir {
        Some(d) => d.clone(),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .ok_or("cannot locate the folder holding aether-cook; pass --bin-dir")?,
    };
    let bin_path = ["", ".exe"]
        .iter()
        .map(|ext| bin_dir.join(format!("{bin_stem}{ext}")))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "'{bin_stem}' not found in '{}': build it first (cargo build --profile shipping -p {}{}) or pass --bin-dir",
                bin_dir.display(),
                if target.server { "aether-server" } else { "aether-player" },
                if target.server { "" } else { " --no-default-features" }
            )
        })?;
    let bin_bytes = fs::read(&bin_path).map_err(|e| format!("read '{}': {e}", bin_path.display()))?;
    let fmt = BinFormat::sniff(&bin_bytes)
        .ok_or_else(|| format!("'{}' is not a recognised executable", bin_path.display()))?;
    if let Some(need) = need_fmt {
        if need != fmt {
            return Err(format!(
                "target '{}' needs a {} executable but '{}' is {}: build the player for that platform and pass --bin-dir",
                cfg.target,
                need.name(),
                bin_path.display(),
                fmt.name()
            ));
        }
    }

    fs::create_dir_all(&cfg.output).map_err(|e| format!("create '{}': {e}", cfg.output.display()))?;
    let game_dir = cfg.output.join(&name);
    if game_dir.exists() {
        if !game_dir.join("game_manifest.json").is_file() {
            return Err(format!(
                "'{}' exists and is not a previous package; refusing to overwrite it",
                game_dir.display()
            ));
        }
        fs::remove_dir_all(&game_dir).map_err(|e| format!("clear '{}': {e}", game_dir.display()))?;
    }

    // Cook into a staging folder next to the package.
    let stage = cfg.output.join(format!(".{name}-stage"));
    let mut cook_cfg = cfg.clone();
    cook_cfg.output = stage.clone();
    let key = match (cfg.key, popts.encrypt) {
        (Some(k), _) => Some(k),
        (None, true) => Some(random_key()),
        (None, false) => None,
    };
    cook_cfg.key = key;
    let cook = run_cook(&cook_cfg)?;
    let apak_src = stage.join("cooked.apak");

    fs::create_dir_all(&game_dir).map_err(|e| format!("create '{}': {e}", game_dir.display()))?;
    let exe_ext = if fmt == BinFormat::Pe { ".exe" } else { "" };
    let exe_name = format!("{name}{exe_ext}");
    let pak_name = format!("{name}.apak");
    fs::write(game_dir.join(&exe_name), &bin_bytes).map_err(|e| format!("write exe: {e}"))?;
    fs::copy(&apak_src, game_dir.join(&pak_name)).map_err(|e| format!("copy pak: {e}"))?;
    let mut files = vec![exe_name.clone(), pak_name.clone()];
    let key_name = format!("{name}.key");
    if let Some(k) = &key {
        // The key ships beside the pak so the launcher can pass it: this deters casual
        // extraction, it is not DRM (anyone holding the folder can decrypt).
        fs::write(game_dir.join(&key_name), format!("{}\n", to_hex(k)))
            .map_err(|e| format!("write key: {e}"))?;
        files.push(key_name.clone());
    }

    let player_flags = if target.server { "--bind 0.0.0.0:7777" } else { "" };
    let (launcher_name, launcher_body) = if fmt == BinFormat::Pe {
        let keyed = if key.is_some() {
            format!("set /p AETHER_TITLE_KEY=<\"%~dp0{key_name}\"\r\n")
        } else {
            String::new()
        };
        let keyflag = if key.is_some() { " --key-env AETHER_TITLE_KEY" } else { "" };
        (
            "launch.bat".to_string(),
            format!("@echo off\r\n{keyed}\"%~dp0{exe_name}\" --pak \"%~dp0{pak_name}\"{keyflag} {player_flags} %*\r\n"),
        )
    } else {
        let keyed = if key.is_some() {
            format!("AETHER_TITLE_KEY=\"$(cat \"$d/{key_name}\")\"\nexport AETHER_TITLE_KEY\n")
        } else {
            String::new()
        };
        let keyflag = if key.is_some() { " --key-env AETHER_TITLE_KEY" } else { "" };
        (
            "launch.sh".to_string(),
            format!("#!/usr/bin/env sh\nd=\"$(dirname \"$0\")\"\nchmod +x \"$d/{exe_name}\" 2>/dev/null\n{keyed}exec \"$d/{exe_name}\" --pak \"$d/{pak_name}\"{keyflag} {player_flags} \"$@\"\n"),
        )
    };
    fs::write(game_dir.join(&launcher_name), launcher_body).map_err(|e| format!("write launcher: {e}"))?;
    files.push(launcher_name.clone());

    // Symbols stay out of the game folder.
    let symbols = find_symbol_files(&bin_dir, bin_stem);
    let sym_dir = cfg.output.join(format!("{name}-symbols"));
    let mut sym_records = Vec::new();
    if !symbols.is_empty() {
        let _ = fs::remove_dir_all(&sym_dir);
        fs::create_dir_all(&sym_dir).map_err(|e| format!("create symbols dir: {e}"))?;
        for s in &symbols {
            let fname = s.file_name().expect("symbol file has a name");
            fs::copy(s, sym_dir.join(fname)).map_err(|e| format!("copy symbols: {e}"))?;
            sym_records.push(file_record(&sym_dir, &fname.to_string_lossy())?);
        }
        fs::write(
            sym_dir.join("symbols_manifest.json"),
            serde_json::to_vec_pretty(&json!({
                "executable": exe_name,
                "executable_sha256": to_hex(&sha256(&bin_bytes)),
                "symbol_files": sym_records,
            }))
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("write symbols manifest: {e}"))?;
    }

    let mut records = Vec::new();
    for f in &files {
        records.push(file_record(&game_dir, f)?);
    }
    let manifest = json!({
        "game_name": name,
        "engine": "AetherEngine",
        "target": target.canonical,
        "build_config": cfg.config.name(),
        "server": target.server,
        "executable": exe_name,
        "executable_format": fmt.name(),
        "executable_sha256": to_hex(&sha256(&bin_bytes)),
        "pak": pak_name,
        "pak_id": cook["apak_id"],
        "encrypted": key.is_some(),
        "key_file": key.as_ref().map(|_| key_name.clone()),
        "launcher": launcher_name,
        "symbols_folder": (!symbols.is_empty()).then(|| format!("{name}-symbols")),
        "files": records,
    });
    fs::write(
        game_dir.join("game_manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write manifest: {e}"))?;
    let _ = fs::remove_dir_all(&stage);

    let mut zip_path = None;
    let mut sym_zip_path = None;
    if popts.zip {
        let tag = target.canonical.to_ascii_lowercase();
        let mut z = ZipBuilder::new();
        let mut all = files.clone();
        all.push("game_manifest.json".to_string());
        for f in &all {
            let exec = f == &exe_name || f.ends_with(".sh");
            z.add(&format!("{name}/{f}"), &fs::read(game_dir.join(f)).map_err(|e| e.to_string())?, if exec { 0o755 } else { 0o644 })?;
        }
        let p = cfg.output.join(format!("{name}-{tag}.zip"));
        fs::write(&p, z.finish()).map_err(|e| format!("write zip: {e}"))?;
        zip_path = Some(p.display().to_string());
        if !symbols.is_empty() {
            let mut sz = ZipBuilder::new();
            for e in fs::read_dir(&sym_dir).map_err(|e| e.to_string())?.flatten() {
                sz.add(
                    &format!("{name}-symbols/{}", e.file_name().to_string_lossy()),
                    &fs::read(e.path()).map_err(|e| e.to_string())?,
                    0o644,
                )?;
            }
            let sp = cfg.output.join(format!("{name}-{tag}-symbols.zip"));
            fs::write(&sp, sz.finish()).map_err(|e| format!("write symbols zip: {e}"))?;
            sym_zip_path = Some(sp.display().to_string());
        }
    }

    // Server packages can prove they run: boot with the packaged pak and tick a few frames.
    let mut smoke = Value::Null;
    if popts.smoke {
        if !target.server {
            return Err("--smoke only runs for --target server (the player needs a GPU window)".to_string());
        }
        let host_fmt = if cfg!(windows) { BinFormat::Pe } else if cfg!(target_os = "macos") { BinFormat::MachO } else { BinFormat::Elf };
        if fmt != host_fmt {
            return Err(format!("--smoke: the packaged server is {} and cannot run on this host", fmt.name()));
        }
        let mut cmd = std::process::Command::new(game_dir.join(&exe_name));
        cmd.args(["--pak"]).arg(game_dir.join(&pak_name));
        if let Some(k) = &key {
            cmd.args(["--key-hex", &to_hex(k)]);
        }
        cmd.args(["--bind", "127.0.0.1:0", "--smoke-frames", "5"]);
        let t = std::time::Instant::now();
        let out = cmd.output().map_err(|e| format!("run packaged server: {e}"))?;
        smoke = json!({
            "exit_ok": out.status.success(),
            "wall_ms": t.elapsed().as_secs_f64() * 1e3,
            "stdout_tail": String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or("").to_string(),
        });
        if !out.status.success() {
            return Err(format!("packaged server smoke failed: {}", String::from_utf8_lossy(&out.stderr)));
        }
    }

    Ok(json!({
        "ok": true,
        "package_dir": game_dir.display().to_string(),
        "launcher": game_dir.join(&launcher_name).display().to_string(),
        "zip": zip_path,
        "symbols_dir": (!symbols.is_empty()).then(|| sym_dir.display().to_string()),
        "symbols_zip": sym_zip_path,
        "symbol_files": symbols.len(),
        "encrypted": key.is_some(),
        "executable_format": fmt.name(),
        "cook": cook,
        "smoke": smoke,
    }))
}
