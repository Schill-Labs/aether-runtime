//! Native Project Porter, One-Click Standalone Game Export, Multiplayer PIE,
//! Starter Game Templates, and Ed25519 License Hub for `aether-studio`.

use crate::pipeline_bridge::{
    HarnessAction, PipelineAction, PipelineBridgeState, VramProfile,
};
use crate::templates::{apply_template, GameTemplate};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::{EntityId, NetworkReplicationComponent};
use aether_host::HostCore;
use aether_render::{ApakCrypto, PlatformTarget};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StandaloneExportReport {
    pub ok: bool,
    pub output_dir: String,
    pub game_name: String,
    pub pak_path: String,
    pub encrypted: bool,
    /// Path of the hex title-key file (`<game>.key`) when `encrypted`, otherwise `None`.
    pub key_path: Option<String>,
    pub exe_copied: bool,
    pub launch_script: String,
}

/// Fresh random 256-bit per-title key from the OS CSPRNG (via `ApakCrypto::generate_nonce`,
/// which draws from `getrandom`): three 96-bit draws, 32 bytes kept.
fn generate_title_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    for chunk in key.chunks_mut(12) {
        let n = ApakCrypto::generate_nonce();
        chunk.copy_from_slice(&n[..chunk.len()]);
    }
    key
}

fn key_to_hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

/// Package the active `UnifiedScene` into a clean standalone game folder
/// (`<game>.apak` + player binary + launcher).
///
/// The archive is produced by the real engine cooker (`EditorState::cook_shipped_scene`), so it
/// contains `scene.aether`, `manifest.json`, meshes, BC7/BC6H textures and a precompiled shader
/// bundle, and is accepted by `aether-player`'s loader. When `encrypt` is true the archive is
/// ChaCha20-Poly1305 encrypted (`.apak` v2) with a fresh random per-title key that is written to
/// `<game>.key` next to it. No editor code or private signing keys are written to `output_dir`.
pub fn export_standalone_game(
    host: &mut HostCore,
    output_dir: &Path,
    game_name: &str,
    encrypt: bool,
) -> Result<StandaloneExportReport, String> {
    let clean_name: String = game_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let game = if clean_name.is_empty() {
        "AetherGame".to_string()
    } else {
        clean_name
    };
    std::fs::create_dir_all(output_dir).map_err(|e| format!("create export dir failed: {e}"))?;

    let assets = aether_host::shipped::collect(host.unified());
    let entity_count = assets.scene.len();

    // Cook into a private staging folder (the cooker also writes its own sidecar scripts),
    // then keep only the archive.
    let stage_dir = output_dir.join(format!(".aether_cook_stage_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage_dir);
    let title_key = if encrypt { Some(generate_title_key()) } else { None };
    let cook_result = host.session_mut().editor_mut().cook_shipped_scene(
        &stage_dir,
        &assets,
        title_key.as_ref(),
        PlatformTarget::PcDx12Ultra,
    );
    let pak_path = output_dir.join(format!("{game}.apak"));
    let staged = stage_dir.join("game.apak");
    let finish = cook_result.and_then(|_| {
        if std::fs::rename(&staged, &pak_path).is_err() {
            std::fs::copy(&staged, &pak_path)
                .map_err(|e| format!("write .apak failed: {e}"))?;
        }
        Ok(())
    });
    let _ = std::fs::remove_dir_all(&stage_dir);
    finish.map_err(|e| format!("cooking .apak failed (use `aether-cook` for full control): {e}"))?;

    let key_path = match &title_key {
        Some(key) => {
            let p = output_dir.join(format!("{game}.key"));
            std::fs::write(&p, format!("{}\n", key_to_hex(key)))
                .map_err(|e| format!("write title key file failed: {e}"))?;
            Some(p)
        }
        None => None,
    };

    // Copy sibling `aether-player.exe` if present next to `aether-studio.exe`
    let mut exe_copied = false;
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            let player_src = dir.join(if cfg!(windows) {
                "aether-player.exe"
            } else {
                "aether-player"
            });
            if player_src.is_file() {
                let dst = output_dir.join(if cfg!(windows) {
                    format!("{game}.exe")
                } else {
                    game.clone()
                });
                if std::fs::copy(&player_src, &dst).is_ok() {
                    exe_copied = true;
                }
            }
        }
    }

    let launch_script_path = output_dir.join(if cfg!(windows) {
        format!("Launch_{game}.bat")
    } else {
        format!("launch_{game}.sh")
    });
    // NOTE: the title key is shipped in `<game>.key` next to the archive and the launcher reads
    // it from there, so it only obscures the assets from casual extraction. Anyone with the
    // folder can decrypt the pak. It is not DRM.
    let launch_body = match (cfg!(windows), key_path.is_some()) {
        (true, true) => format!(
            "@echo off\r\nREM The key file ships beside the pak: this only obscures the assets, it is not DRM.\r\nset /p AETHER_TITLE_KEY=<\"%~dp0{game}.key\"\r\n\"%~dp0{game}.exe\" --pak \"%~dp0{game}.apak\" --key-env AETHER_TITLE_KEY --dx12\r\n"
        ),
        (true, false) => {
            format!("@echo off\r\n\"%~dp0{game}.exe\" --pak \"%~dp0{game}.apak\" --dx12\r\n")
        }
        (false, true) => format!(
            "#!/usr/bin/env sh\n# The key file ships beside the pak: this only obscures the assets, it is not DRM.\nd=\"$(dirname \"$0\")\"\nAETHER_TITLE_KEY=\"$(cat \"$d/{game}.key\")\"\nexport AETHER_TITLE_KEY\nexec \"$d/{game}\" --pak \"$d/{game}.apak\" --key-env AETHER_TITLE_KEY --vulkan\n"
        ),
        (false, false) => format!(
            "#!/usr/bin/env sh\nexec \"$(dirname \"$0\")/{game}\" --pak \"$(dirname \"$0\")/{game}.apak\" --vulkan\n"
        ),
    };
    std::fs::write(&launch_script_path, launch_body)
        .map_err(|e| format!("write launcher failed: {e}"))?;

    let manifest = serde_json::json!({
        "game_name": game,
        "engine": "AetherEngine",
        "royalty_percent": 0,
        "pak_file": pak_path.file_name().and_then(|n| n.to_str()).unwrap_or("game.apak"),
        "encrypted_v2": encrypt,
        "key_file": key_path.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()),
        "entities": entity_count,
        "exe_bundled": exe_copied,
    });
    let manifest_path = output_dir.join("game_manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".to_string()),
    )
    .map_err(|e| format!("write manifest failed: {e}"))?;

    Ok(StandaloneExportReport {
        ok: true,
        output_dir: output_dir.to_string_lossy().into_owned(),
        game_name: game,
        pak_path: pak_path.to_string_lossy().into_owned(),
        encrypted: encrypt,
        key_path: key_path.map(|p| p.to_string_lossy().into_owned()),
        exe_copied,
        launch_script: launch_script_path.to_string_lossy().into_owned(),
    })
}

pub struct ShipPorterPanel {
    pub active_template: GameTemplate,
    pub export_dir: PathBuf,
    pub game_name: String,
    pub encrypt_pak: bool,
    pub multiplayer_clients: u32,
    /// Plugins panel (list, enable/disable, reload) shown under the Ship toolbar when toggled.
    pub plugins_panel: crate::plugins_panel::PluginsPanel,
    pub show_plugins: bool,
    pub pipeline: PipelineBridgeState,
    pub status: String,
}

impl Default for ShipPorterPanel {
    fn default() -> Self {
        Self {
            active_template: GameTemplate::PhotorealShowcase,
            export_dir: std::env::temp_dir().join("AetherStandaloneExport"),
            game_name: "MyAetherGame".to_string(),
            encrypt_pak: true,
            multiplayer_clients: 2,
            plugins_panel: crate::plugins_panel::PluginsPanel::default(),
            show_plugins: false,
            pipeline: PipelineBridgeState::default(),
            status: "Ready to Port, Export, or Launch Multiplayer PIE".to_string(),
        }
    }
}

impl ShipPorterPanel {
    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        selected: Option<EntityId>,
        workspace_dir: &Path,
        bounds: Rect,
    ) -> bool {
        if let Some(done_msg) = self.pipeline.poll_completion() {
            self.status = done_msg;
        }
        let mut scene_changed = false;
        ui.draw.set_clip(Some(bounds.clip_u32()));
        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            [0.09, 0.095, 0.105, 0.96],
            ui.palette.border,
            1.0,
            0.0,
        );

        let pad = 10.0;
        let mut y = bounds.y + pad;
        let tier = host.license().effective_tier().display_name();
        ui.label(
            bounds.x + pad,
            y,
            ui.palette.text_primary,
            &format!("Ship, Templates, Project Porter & Multiplayer  |  Tier: {tier} (0% Royalty)"),
        );
        y += 24.0;

        // 1. Starter Templates Row
        ui.label(bounds.x + pad, y, ui.palette.text_muted, "Templates:");
        let mut tx = bounds.x + pad + 82.0;
        for tmpl in GameTemplate::ALL {
            let bw = 88.0;
            if tx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                &format!("ship.tmpl.{}", tmpl.as_str()),
                Rect::new(tx, y - 2.0, bw, 24.0),
                tmpl.label(),
                self.active_template == tmpl,
            ) {
                apply_template(host, tmpl);
                self.active_template = tmpl;
                self.status = format!("Loaded template: {}", tmpl.label());
                scene_changed = true;
            }
            tx += bw + 4.0;
        }
        y += 32.0;

        // 2. Unity / Unreal Project Porter Row
        let mut px = bounds.x + pad;
        if px + 148.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.port.unity",
                Rect::new(px, y, 148.0, 24.0),
                "Export Unity Script",
                false,
            )
        {
            let script = aether_host::project_porter::generate_unity_companion_script();
            let dst = self.export_dir.join("AetherExportUnity.cs");
            let _ = std::fs::create_dir_all(&self.export_dir);
            match std::fs::write(&dst, script) {
                Ok(_) => self.status = format!("Saved {}", dst.display()),
                Err(e) => self.status = format!("Unity script err: {e}"),
            }
        }
        px += 154.0;
        if px + 154.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.port.unreal",
                Rect::new(px, y, 154.0, 24.0),
                "Export Unreal Script",
                false,
            )
        {
            let script = aether_host::project_porter::generate_unreal_companion_script();
            let dst = self.export_dir.join("aether_export_unreal.py");
            let _ = std::fs::create_dir_all(&self.export_dir);
            match std::fs::write(&dst, script) {
                Ok(_) => self.status = format!("Saved {}", dst.display()),
                Err(e) => self.status = format!("Unreal script err: {e}"),
            }
        }
        y += 32.0;

        // 3. One-Click Standalone Export + Multiplayer Replication Row
        let mut ex = bounds.x + pad;
        if ex + 160.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.export",
                Rect::new(ex, y, 160.0, 26.0),
                "Export Standalone Game",
                true,
            )
        {
            match export_standalone_game(host, &self.export_dir, &self.game_name, self.encrypt_pak)
            {
                Ok(rep) => {
                    self.status = format!(
                        "Exported {} -> {} (exe={})",
                        rep.game_name, rep.pak_path, rep.exe_copied
                    );
                }
                Err(e) => self.status = format!("Export failed: {e}"),
            }
        }
        ex += 166.0;
        if ex + 128.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.net.rep",
                Rect::new(ex, y, 128.0, 26.0),
                "Toggle Replicate",
                selected.and_then(|id| host.unified().scene.get(id)).and_then(|e| e.network.as_ref()).is_some_and(|n| n.replicated),
            )
        {
            if let Some(eid) = selected {
                if let Some(ent) = host.unified_mut().scene.get_mut(eid) {
                    let next = !ent.network.as_ref().is_some_and(|n| n.replicated);
                    ent.network = Some(NetworkReplicationComponent {
                        replicated: next,
                        ..Default::default()
                    });
                    self.status = format!(
                        "Entity #{} replication: {}",
                        eid.0,
                        if next { "ON (60Hz)" } else { "OFF" }
                    );
                    scene_changed = true;
                }
            }
        }
        ex += 134.0;
        if ex + 150.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.net.mp_pie",
                Rect::new(ex, y, 150.0, 26.0),
                "MP PIE (1S + 2C)",
                false,
            )
        {
            self.status = format!(
                "MP PIE ready: aether-player --dedicated-server 127.0.0.1:7777 + {} clients",
                self.multiplayer_clients
            );
        }
        ex += 156.0;
        if ex + 130.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "ship.plugins.reload",
                Rect::new(ex, y, 130.0, 26.0),
                &format!("Plugins ({})", host.plugins().len()),
                self.show_plugins,
            )
        {
            self.show_plugins = !self.show_plugins;
            if self.show_plugins {
                self.plugins_panel.rescan(host.plugins_mut());
            }
        }
        y += 34.0;
        if self.show_plugins {
            let area = Rect::new(bounds.x + pad, y, bounds.w - 2.0 * pad, (bounds.bottom() - pad - 22.0 - y).max(0.0));
            self.plugins_panel.render(ui, host.plugins_mut(), area);
            // The panel replaces the pipeline/harness rows while open; keep the status line.
            y = bounds.bottom() - pad - 20.0;
        }

        // 4. Windows Pipeline & DCC Row (aether-pipeline.cmd)
        if y + 26.0 <= bounds.bottom() - pad - 22.0 {
            ui.label(bounds.x + pad, y + 3.0, ui.palette.text_muted, "Pipeline:");
            let mut wx = bounds.x + pad + 70.0;
            let pipe_btns: [(&str, &str, f32, PipelineAction); 10] = [
                ("ship.pipe.doctor", "Doctor", 64.0, PipelineAction::DoctorJson),
                ("ship.pipe.vram_rt", "VRAM:RT", 74.0, PipelineAction::VramSwitch(VramProfile::StudioRt)),
                ("ship.pipe.vram_comfy", "VRAM:Comfy", 92.0, PipelineAction::VramSwitch(VramProfile::ComfyUiPbr)),
                ("ship.pipe.vram_llm", "VRAM:LLM", 80.0, PipelineAction::VramSwitch(VramProfile::OllamaLlm)),
                ("ship.pipe.blender", "Blender", 68.0, PipelineAction::LaunchDcc("blender")),
                ("ship.pipe.matmaker", "MatMaker", 80.0, PipelineAction::LaunchDcc("material-maker")),
                ("ship.pipe.trench", "Trench", 64.0, PipelineAction::LaunchDcc("trenchbroom")),
                ("ship.pipe.inky", "Inky", 52.0, PipelineAction::LaunchDcc("inky")),
                ("ship.pipe.start_ai", "Start AI", 68.0, PipelineAction::StartService("all")),
                ("ship.pipe.stop_ai", "Stop AI", 64.0, PipelineAction::StopService("all")),
            ];
            for (id, label, bw, action) in pipe_btns {
                if wx + bw > bounds.right() - pad {
                    break;
                }
                if ui.button(
                    PanelId::Viewport,
                    id,
                    Rect::new(wx, y, bw, 24.0),
                    label,
                    false,
                ) {
                    match self.pipeline.spawn_pipeline(action) {
                        Ok(msg) | Err(msg) => self.status = msg,
                    }
                }
                wx += bw + 4.0;
            }
            y += 30.0;
        }

        // 5. Aether Game Harness Row (aether-harness.cmd)
        if y + 26.0 <= bounds.bottom() - pad - 22.0 {
            ui.label(bounds.x + pad, y + 3.0, ui.palette.text_muted, "Harness:");
            let mut hx = bounds.x + pad + 70.0;
            let proj = workspace_dir.to_path_buf();
            let harness_btns: [(&str, &str, f32, HarnessAction); 5] = [
                ("ship.harn.gate", "Gate", 56.0, HarnessAction::Gate { project_dir: proj.clone() }),
                ("ship.harn.verify", "Verify Fast", 92.0, HarnessAction::VerifyFast { project_dir: proj.clone() }),
                ("ship.harn.film", "Filmstrip", 80.0, HarnessAction::Filmstrip { project_dir: proj.clone() }),
                ("ship.harn.critic", "Critic VLM", 86.0, HarnessAction::PlaytestCritic { project_dir: proj, vlm: true }),
                ("ship.harn.bench", "OneShot Bench", 112.0, HarnessAction::BenchmarkOneshot),
            ];
            for (id, label, bw, action) in harness_btns {
                if hx + bw > bounds.right() - pad {
                    break;
                }
                if ui.button(
                    PanelId::Viewport,
                    id,
                    Rect::new(hx, y, bw, 24.0),
                    label,
                    false,
                ) {
                    match self.pipeline.spawn_harness(action) {
                        Ok(msg) | Err(msg) => self.status = msg,
                    }
                }
                hx += bw + 4.0;
            }
            y += 30.0;
        }

        if y + 40.0 <= bounds.bottom() - pad {
            let gate_str = self
                .pipeline
                .last_gate
                .as_deref()
                .map(|g| format!("  |  Gate: {g}"))
                .unwrap_or_default();
            let busy = if self.pipeline.is_running() { " [Running]" } else { "" };
            ui.label(
                bounds.x + pad,
                y,
                ui.palette.text_muted,
                &format!("Suite: {}{gate_str}{busy}", self.pipeline.last_status),
            );
            y += 20.0;
        }

        if y + 20.0 <= bounds.bottom() - pad {
            ui.label(bounds.x + pad, y, ui.palette.accent_amber, &self.status);
        }

        scene_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::world_doc::UnifiedScene;
    use aether_render::ApakReader;

    fn open_host(tmp: &Path) -> HostCore {
        let cfg = aether_host::AppConfig {
            width: 64,
            height: 64,
            backend: wgpu::Backends::PRIMARY,
            ray_traced_shadows: false,
            taa: false,
        };
        HostCore::open_offline_with_paths(cfg, tmp.join("vault.json"), tmp.join("cache"))
            .expect("open offline host")
    }

    fn parse_hex_key(text: &str) -> [u8; 32] {
        let t = text.trim();
        assert_eq!(t.len(), 64, "key file must hold 64 hex chars");
        let mut out = [0u8; 32];
        for i in 0..32 {
            out[i] = u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).expect("hex");
        }
        out
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
    }

    fn check_loadable(reader: &ApakReader<'_>, expected_scene: &str) {
        reader.verify_all().expect("verify_all");
        let scene_bytes = reader
            .get("scene.aether")
            .expect("get scene")
            .expect("scene.aether entry");
        assert_eq!(scene_bytes, expected_scene.as_bytes(), "scene must round-trip byte-identical");
        // Same checks the Player loader performs.
        UnifiedScene::from_aether_text(std::str::from_utf8(scene_bytes).unwrap())
            .expect("Player parses scene.aether");
        let manifest: serde_json::Value = serde_json::from_slice(
            reader.get("manifest.json").unwrap().expect("manifest.json entry"),
        )
        .expect("manifest.json is JSON");
        assert_eq!(manifest["scene_entry"], "scene.aether");
        let bundle = reader.read_shader_bundle().expect("shader bundle").expect("bundle entry");
        assert!(!bundle.entries.is_empty());
    }

    #[test]
    fn standalone_export_roundtrips_through_apak_reader() {
        let tmp = std::env::temp_dir().join(format!("aether_export_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut host = open_host(&tmp);
        let mut expected = host.unified().scene.clone();
        expected.propagate_transforms();
        let expected_text = expected.to_aether_text();
        assert!(!expected_text.is_empty());

        // Plain (v1).
        let out_plain = tmp.join("dist_plain");
        let rep = export_standalone_game(&mut host, &out_plain, "TestQuest", false)
            .expect("plain export");
        assert!(rep.ok && !rep.encrypted && rep.key_path.is_none());
        assert!(Path::new(&rep.launch_script).is_file());
        assert!(out_plain.join("game_manifest.json").is_file());
        assert!(!out_plain.join("TestQuest.key").exists());
        let bytes = std::fs::read(&rep.pak_path).unwrap();
        assert_eq!(&bytes[0..4], b"APAK");
        let reader = ApakReader::open(&bytes).expect("Player-compatible v1 open");
        check_loadable(&reader, &expected_text);

        // Encrypted (v2).
        let out_enc = tmp.join("dist_enc");
        let rep = export_standalone_game(&mut host, &out_enc, "TestQuest", true)
            .expect("encrypted export");
        assert!(rep.encrypted);
        let key_path = rep.key_path.clone().expect("key path in report");
        let key = parse_hex_key(&std::fs::read_to_string(&key_path).unwrap());
        assert_ne!(key, [0u8; 32]);
        let bytes = std::fs::read(&rep.pak_path).unwrap();
        assert_eq!(&bytes[0..4], b"APAK");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
        assert!(
            !contains(&bytes, expected_text.as_bytes()),
            "scene text must not appear in clear in the encrypted pak"
        );
        assert!(!contains(&bytes, b"scene.aether"), "entry names must be encrypted too");
        let reader = ApakReader::open_encrypted(&bytes, &key).expect("open with right key");
        assert!(reader.is_encrypted());
        check_loadable(&reader, &expected_text);
        let mut wrong = key;
        wrong[0] ^= 0xff;
        assert!(ApakReader::open_encrypted(&bytes, &wrong).is_err(), "wrong key must fail");
        assert!(ApakReader::open(&bytes).is_err(), "v2 must not open as plain");

        // Launcher passes the key file to the player; key is not in the launcher text.
        let launcher = std::fs::read_to_string(&rep.launch_script).unwrap();
        assert!(launcher.contains("--key-env"));
        assert!(launcher.contains("TestQuest.key"));
        assert!(!launcher.contains(&key_to_hex(&key)));

        // Keys are fresh per export.
        let rep2 = export_standalone_game(&mut host, &tmp.join("dist_enc2"), "TestQuest", true)
            .expect("second encrypted export");
        let key2 = parse_hex_key(&std::fs::read_to_string(rep2.key_path.unwrap()).unwrap());
        assert_ne!(key, key2);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
