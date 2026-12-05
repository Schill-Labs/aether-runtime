use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Graphics API backend selection for `aether-studio`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendPreference {
    #[default]
    Auto,
    Dx12,
    Vulkan,
}

impl BackendPreference {
    pub fn to_wgpu_backends(self) -> wgpu::Backends {
        match self {
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Auto => {
                #[cfg(windows)]
                {
                    wgpu::Backends::DX12 | wgpu::Backends::VULKAN
                }
                #[cfg(not(windows))]
                {
                    wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::GL
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Dx12 => "DX12",
            Self::Vulkan => "Vulkan",
        }
    }
}

/// Swapchain presentation mode preference targeting 120-240 Hz low-latency or vsync.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresentModePreference {
    #[default]
    Auto,
    Immediate,
    Mailbox,
    Fifo,
}

impl PresentModePreference {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "immediate" | "uncapped" | "tearing" => Ok(Self::Immediate),
            "mailbox" | "fast" => Ok(Self::Mailbox),
            "fifo" | "vsync" => Ok(Self::Fifo),
            other => Err(format!(
                "invalid --present-mode '{other}'; expected auto|immediate|mailbox|fifo"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Immediate => "immediate",
            Self::Mailbox => "mailbox",
            Self::Fifo => "fifo",
        }
    }
}

impl From<PresentModePreference> for aether_render::PresentModePreference {
    fn from(pref: PresentModePreference) -> Self {
        match pref {
            PresentModePreference::Auto => Self::Auto,
            PresentModePreference::Immediate => Self::Immediate,
            PresentModePreference::Mailbox => Self::Mailbox,
            PresentModePreference::Fifo => Self::Fifo,
        }
    }
}

/// Graphics quality preset for `aether-studio`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphicsPresetPreference {
    #[default]
    UltraCinema,
    PathTracer,
    HighRt,
    Balanced,
    Performance,
}

impl GraphicsPresetPreference {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match aether_render::GraphicsPreset::parse_name(raw) {
            Some(aether_render::GraphicsPreset::UltraCinema) => Ok(Self::UltraCinema),
            Some(aether_render::GraphicsPreset::PathTracer) => Ok(Self::PathTracer),
            Some(aether_render::GraphicsPreset::HighRt) => Ok(Self::HighRt),
            Some(aether_render::GraphicsPreset::Balanced) => Ok(Self::Balanced),
            Some(aether_render::GraphicsPreset::Performance) => Ok(Self::Performance),
            None => Err(format!(
                "invalid --preset '{raw}'; expected ultra|pathtrace|high_rt|balanced|perf"
            )),
        }
    }

    pub fn from_render(preset: aether_render::GraphicsPreset) -> Self {
        match preset {
            aether_render::GraphicsPreset::UltraCinema => Self::UltraCinema,
            aether_render::GraphicsPreset::PathTracer => Self::PathTracer,
            aether_render::GraphicsPreset::HighRt => Self::HighRt,
            aether_render::GraphicsPreset::Balanced => Self::Balanced,
            aether_render::GraphicsPreset::Performance => Self::Performance,
        }
    }

    pub fn requires_rt(self) -> bool {
        matches!(self, Self::UltraCinema | Self::PathTracer | Self::HighRt)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::UltraCinema => "Ultra Cinema",
            Self::PathTracer => "Path Tracer",
            Self::HighRt => "High RT",
            Self::Balanced => "Balanced",
            Self::Performance => "Perf",
        }
    }
}

impl From<GraphicsPresetPreference> for aether_render::GraphicsPreset {
    fn from(pref: GraphicsPresetPreference) -> Self {
        match pref {
            GraphicsPresetPreference::UltraCinema => Self::UltraCinema,
            GraphicsPresetPreference::PathTracer => Self::PathTracer,
            GraphicsPresetPreference::HighRt => Self::HighRt,
            GraphicsPresetPreference::Balanced => Self::Balanced,
            GraphicsPresetPreference::Performance => Self::Performance,
        }
    }
}

/// High-level execution mode selected from CLI flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliMode {
    #[default]
    Interactive,
    SmokeTest,
    HeadlessUiTest,
    Help,
}

/// Parsed CLI options and runtime configuration for `StudioApp`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioConfig {
    pub width: u32,
    pub height: u32,
    pub backend: BackendPreference,
    pub present_mode: PresentModePreference,
    pub fps_cap: u32,
    /// Close the window by itself after this many seconds (for measurements).
    pub exit_after_secs: Option<f32>,
    pub scene_path: Option<PathBuf>,
    pub workspace_dir: PathBuf,
    pub offline: bool,
    pub ray_traced_shadows: bool,
    pub graphics_preset: GraphicsPresetPreference,
    /// A preset was asked for, so the viewport previews it instead of the shipped image.
    #[serde(default)]
    pub preview_preset: bool,
    pub capture_png: Option<PathBuf>,
    pub mode: CliMode,
    pub title: String,
    pub vault_path: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub license_path: Option<PathBuf>,
    pub license_token: Option<String>,
    pub check_feature: Option<String>,
    pub smoke_test: bool,
    pub headless_ui_test: bool,
    pub headless_cli: Box<HeadlessCliOptions>,
    /// Where the panel layout is kept between sessions. `None` keeps it in the user's
    /// application data folder, or nowhere when `offline`.
    #[serde(default)]
    pub layout_path: Option<PathBuf>,
    /// Drawers to open at start: `outliner`, `inspector`, `content`, or `all`.
    #[serde(default)]
    pub open_panels: Vec<String>,
    /// Start in focus mode (no panels, only the viewport).
    #[serde(default)]
    pub focus_mode: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadlessCliOptions {
    pub out_scene_path: Option<PathBuf>,
    pub import_path: Option<PathBuf>,
    pub ui_script_path: Option<PathBuf>,
    pub ui_layout_path: Option<PathBuf>,
    pub byok_smoke: bool,
    pub pie_smoke: bool,
    pub pie_invalid_input_check: bool,
    pub pie_hud_check: bool,
    pub audio_hrtf_check: bool,
    pub blueprint_roundtrip_path: Option<PathBuf>,
}

pub type CliOptions = StudioConfig;

impl Default for StudioConfig {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            backend: BackendPreference::Auto,
            present_mode: PresentModePreference::Auto,
            fps_cap: 240,
            exit_after_secs: None,
            scene_path: None,
            workspace_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            offline: false,
            ray_traced_shadows: false,
            graphics_preset: GraphicsPresetPreference::UltraCinema,
            preview_preset: false,
            capture_png: None,
            mode: CliMode::Interactive,
            title: "Aether Studio".to_string(),
            vault_path: None,
            cache_dir: None,
            license_path: None,
            license_token: None,
            check_feature: None,
            smoke_test: false,
            headless_ui_test: false,
            headless_cli: Box::default(),
            layout_path: None,
            open_panels: Vec::new(),
            focus_mode: false,
        }
    }
}

impl StudioConfig {
    pub fn parse_env_args() -> Result<Self, String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse_args(&args)
    }

    pub fn parse_args(args: &[String]) -> Result<Self, String> {
        let mut cfg = Self::default();
        let mut raw_width: Option<u32> = None;
        let mut raw_height: Option<u32> = None;
        let mut quality: Option<aether_render::ScalabilityPreset> = None;
        let mut i = 0usize;
        while i < args.len() {
            let arg = args[i].as_str();
            match arg {
                "-h" | "--help" => {
                    cfg.mode = CliMode::Help;
                    return Ok(cfg);
                }
                "--dx12" => cfg.backend = BackendPreference::Dx12,
                "--vulkan" => cfg.backend = BackendPreference::Vulkan,
                "--offline" => cfg.offline = true,
                "--startup-timing" => aether_render::startup::enable(),
                "--quality" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--quality requires a value")?;
                    quality = Some(
                        aether_render::ScalabilityPreset::parse_name(raw).ok_or_else(|| {
                            format!("invalid --quality '{raw}'; expected low|medium|high|ultra|auto")
                        })?,
                    );
                }
                "--ray-shadows" => {
                    cfg.ray_traced_shadows = true;
                    cfg.preview_preset = true;
                }
                "--ultra" => {
                    cfg.preview_preset = true;
                    cfg.graphics_preset = GraphicsPresetPreference::UltraCinema;
                    cfg.ray_traced_shadows = true;
                }
                "--preset" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--preset requires a value")?;
                    let preset = GraphicsPresetPreference::parse(raw)?;
                    cfg.graphics_preset = preset;
                    cfg.preview_preset = true;
                    if preset.requires_rt() {
                        cfg.ray_traced_shadows = true;
                    }
                }
                "--capture-png" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--capture-png requires a file path")?;
                    cfg.capture_png = Some(PathBuf::from(raw));
                    cfg.ray_traced_shadows = true;
                }
                "--smoke-test" => {
                    cfg.smoke_test = true;
                    if !cfg.headless_ui_test {
                        cfg.mode = CliMode::SmokeTest;
                    }
                }
                "--headless-ui-test" => {
                    cfg.headless_ui_test = true;
                    cfg.mode = CliMode::HeadlessUiTest;
                }
                "--width" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--width requires a value")?;
                    let w: u32 = raw
                        .parse()
                        .map_err(|_| format!("invalid --width value '{raw}'"))?;
                    raw_width = Some(w);
                }
                "--height" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--height requires a value")?;
                    let h: u32 = raw
                        .parse()
                        .map_err(|_| format!("invalid --height value '{raw}'"))?;
                    raw_height = Some(h);
                }
                "--present-mode" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--present-mode requires a value")?;
                    cfg.present_mode = PresentModePreference::parse(raw)?;
                }
                "--fps-cap" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--fps-cap requires a value")?;
                    let fps: u32 = raw
                        .parse()
                        .map_err(|_| format!("invalid --fps-cap value '{raw}'"))?;
                    if fps == 0 || fps > 1000 {
                        return Err(format!("--fps-cap {fps} out of range [1..=1000]"));
                    }
                    cfg.fps_cap = fps;
                }
                "--exit-after" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--exit-after requires seconds")?;
                    let secs: f32 = raw
                        .parse()
                        .map_err(|_| format!("invalid --exit-after value '{raw}'"))?;
                    cfg.exit_after_secs = Some(secs.max(0.0));
                }
                "--scene" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--scene requires a file path")?;
                    cfg.scene_path = Some(PathBuf::from(raw));
                }
                "--out-scene" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--out-scene requires a file path")?;
                    cfg.headless_cli.out_scene_path = Some(PathBuf::from(raw));
                }
                "--import" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--import requires a file path")?;
                    cfg.headless_cli.import_path = Some(PathBuf::from(raw));
                }
                "--ui-script" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--ui-script requires a JSON file path")?;
                    cfg.headless_cli.ui_script_path = Some(PathBuf::from(raw));
                }
                "--ui-layout" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--ui-layout requires a JSON file path")?;
                    cfg.headless_cli.ui_layout_path = Some(PathBuf::from(raw));
                }
                "--byok-smoke" => cfg.headless_cli.byok_smoke = true,
                "--pie" | "--pie-smoke" => cfg.headless_cli.pie_smoke = true,
                "--pie-invalid-input-check" => cfg.headless_cli.pie_invalid_input_check = true,
                "--pie-hud-check" => cfg.headless_cli.pie_hud_check = true,
                "--audio-hrtf-check" => cfg.headless_cli.audio_hrtf_check = true,
                "--blueprint-roundtrip" => {
                    i += 1;
                    let raw = args
                        .get(i)
                        .ok_or("--blueprint-roundtrip requires a script path")?;
                    cfg.headless_cli.blueprint_roundtrip_path = Some(PathBuf::from(raw));
                }
                "--layout-file" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--layout-file requires a file path")?;
                    cfg.layout_path = Some(PathBuf::from(raw));
                }
                "--open-panel" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--open-panel requires a panel name")?;
                    cfg.open_panels.push(raw.to_ascii_lowercase());
                }
                "--focus-mode" => cfg.focus_mode = true,
                "--workspace" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--workspace requires a directory path")?;
                    cfg.workspace_dir = PathBuf::from(raw);
                }
                "--license-token" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--license-token requires a token value")?;
                    if raw.trim().is_empty() {
                        return Err("--license-token must not be empty".to_string());
                    }
                    cfg.license_token = Some(raw.trim().to_string());
                }
                "--check-feature" => {
                    i += 1;
                    let raw = args.get(i).ok_or("--check-feature requires a feature name")?;
                    if raw.trim().is_empty() {
                        return Err("--check-feature must not be empty".to_string());
                    }
                    cfg.check_feature = Some(raw.trim().to_string());
                }
                other => {
                    return Err(format!("unsupported argument '{other}' (use --help)"));
                }
            }
            i += 1;
        }
        if let Some(q) = quality {
            // Same resolution the player uses, so both open with identical settings.
            let choice = q.resolve_for_backends(cfg.backend.to_wgpu_backends());
            cfg.graphics_preset = GraphicsPresetPreference::from_render(choice.graphics);
            cfg.ray_traced_shadows = choice.ray_traced;
            cfg.preview_preset = true;
        }
        let is_headless_mode = cfg.smoke_test
            || cfg.headless_ui_test
            || matches!(cfg.mode, CliMode::SmokeTest | CliMode::HeadlessUiTest);
        if let Some(w) = raw_width {
            if is_headless_mode {
                cfg.width = w.clamp(320, 16384);
            } else if !(320..=16384).contains(&w) {
                return Err(format!("--width {w} out of range [320..=16384]"));
            } else {
                cfg.width = w;
            }
        }
        if let Some(h) = raw_height {
            if is_headless_mode {
                cfg.height = h.clamp(240, 16384);
            } else if !(240..=16384).contains(&h) {
                return Err(format!("--height {h} out of range [240..=16384]"));
            } else {
                cfg.height = h;
            }
        }
        Ok(cfg)
    }

    pub fn usage_text() -> &'static str {
        concat!(
            "Aether Studio (native Win32 + DX12/Vulkan desktop editor)\n",
            "Usage: aether-studio [OPTIONS]\n",
            "  --dx12                       Force DirectX 12 backend\n",
            "  --vulkan                     Force Vulkan backend\n",
            "  --width <u32>                Initial window/render width (default 1920)\n",
            "  --height <u32>               Initial window/render height (default 1080)\n",
            "  --present-mode <mode>        auto | immediate | mailbox | fifo\n",
            "  --fps-cap <u32>              Frame cap target Hz (1..=1000, default 240)\n",
            "  --scene <path>               Open initial .aether scene file\n",
            "  --out-scene <path>           Save resulting .aether scene in headless mode\n",
            "  --import <path>              Import mesh/asset in headless mode\n",
            "  --ui-script <path>           Replay deterministic UI actions JSON\n",
            "  --exit-after <seconds>       Close the editor by itself after that long (for measurements)\n",
            "  --ui-layout <path>           Validate declarative HUD/UI layout JSON\n",
            "  --byok-smoke                 Exercise AI Assistant & BYOK account list\n",
            "  --pie-smoke                  Exercise Play-In-Editor simulation tick\n",
            "  --pie-invalid-input-check    Exercise PIE against invalid/NaN input\n",
            "  --pie-hud-check              Exercise PIE + GameUiSubsystem HUD focus/render\n",
            "  --audio-hrtf-check           Exercise HostCore HRTF/spatial audio pipeline\n",
            "  --blueprint-roundtrip <path> Exercise LogicGraph <-> script AST roundtrip\n",
            "  --workspace <dir>            Workspace root for Asset Browser\n",
            "  --license-token <tok>        Activate/verify an aeth_lic_v2 Ed25519 license lease\n",
            "  --check-feature <feat>       Verify enforced license entitlement for feature and exit\n",
            "  --offline                    Run HostCore without network BYOK calls\n",
            "  --ray-shadows                Enable DXR/VK hardware ray-traced sun shadows\n",
            "  --ultra                      Enable Ultra Cinema preset (HW RT GI/Refl + Sky + CinemaPost)\n",
            "  --preset <name>              ultra | pathtrace | high_rt | balanced | perf\n",
            "  --capture-png <path>         Render high-res Ultra Cinema Studio frame to PNG and exit\n",
            "  --layout-file <path>         Keep the panel layout in this file\n",
            "  --open-panel <name>          Start with outliner, inspector, content or all open\n",
            "  --focus-mode                 Start with all panels hidden (F11 toggles)\n",
            "  --quality <level>            low | medium | high | ultra | auto (same presets as the player)\n",
            "  --startup-timing             Print one JSON line of startup milestones (or AETHER_STARTUP_TIMING=1)\n",
            "  --smoke-test                 Run offscreen GPU & UnifiedScene smoke check\n",
            "  --headless-ui-test           Run deterministic UI layout & panel check\n",
            "  -h, --help                   Show this help text\n",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_accepts_startup_timing_flag() {
        let cfg = StudioConfig::parse_args(&["--startup-timing".to_string()]).expect("parse");
        assert!(aether_render::startup::enabled());
        assert_eq!(cfg.mode, CliMode::Interactive);
    }

    #[test]
    fn cli_parses_all_studio_flags_and_rejects_bad_values() {
        let args: Vec<String> = [
            "--vulkan",
            "--width",
            "3840",
            "--height",
            "2160",
            "--present-mode",
            "mailbox",
            "--fps-cap",
            "240",
            "--scene",
            "levels/demo.aether",
            "--license-token",
            "aeth_lic_v2.abc.def",
            "--check-feature",
            "encrypted_apak",
            "--offline",
            "--smoke-test",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let cfg = StudioConfig::parse_args(&args).expect("parse valid cli");
        assert_eq!(cfg.backend, BackendPreference::Vulkan);
        assert_eq!(cfg.width, 3840);
        assert_eq!(cfg.height, 2160);
        assert_eq!(cfg.present_mode, PresentModePreference::Mailbox);
        assert_eq!(cfg.fps_cap, 240);
        assert_eq!(cfg.scene_path, Some(PathBuf::from("levels/demo.aether")));
        assert_eq!(cfg.license_token.as_deref(), Some("aeth_lic_v2.abc.def"));
        assert_eq!(cfg.check_feature.as_deref(), Some("encrypted_apak"));
        assert!(cfg.offline);
        assert!(cfg.smoke_test);
        assert_eq!(cfg.mode, CliMode::SmokeTest);

        let help = StudioConfig::parse_args(&["--help".to_string()]).expect("parse help");
        assert_eq!(help.mode, CliMode::Help);

        assert!(StudioConfig::parse_args(&["--width".to_string(), "100".to_string()]).is_err());
        assert!(StudioConfig::parse_args(&["--present-mode".to_string(), "bad".to_string()]).is_err());
        assert!(StudioConfig::parse_args(&["--license-token".to_string()]).is_err());
        assert!(StudioConfig::parse_args(&["--check-feature".to_string(), "  ".to_string()]).is_err());
        assert!(StudioConfig::parse_args(&["--unknown-flag".to_string()]).is_err());
    }

    #[test]
    fn cli_clamps_dimensions_in_smoke_and_supports_combined_headless_flags() {
        let clamped = StudioConfig::parse_args(&[
            "--smoke-test".to_string(),
            "--width".to_string(),
            "0".to_string(),
            "--height".to_string(),
            "0".to_string(),
        ])
        .expect("clamp smoke dimensions");
        assert!(clamped.width >= 320);
        assert!(clamped.height >= 240);

        assert!(StudioConfig::parse_args(&[
            "--smoke-test".to_string(),
            "--width".to_string(),
            "-5".to_string(),
        ])
        .is_err());

        let combo = StudioConfig::parse_args(&[
            "--smoke-test".to_string(),
            "--headless-ui-test".to_string(),
            "--out-scene".to_string(),
            "out.aether".to_string(),
            "--byok-smoke".to_string(),
            "--pie-smoke".to_string(),
            "--audio-hrtf-check".to_string(),
        ])
        .expect("combined headless flags");
        assert!(combo.smoke_test);
        assert!(combo.headless_ui_test);
        assert_eq!(combo.headless_cli.out_scene_path, Some(PathBuf::from("out.aether")));
        assert!(combo.headless_cli.byok_smoke);
        assert!(combo.headless_cli.pie_smoke);
        assert!(combo.headless_cli.audio_hrtf_check);

        let pie_alias = StudioConfig::parse_args(&["--smoke-test".to_string(), "--pie".to_string()])
            .expect("parse --pie alias");
        assert!(pie_alias.smoke_test);
        assert!(pie_alias.headless_cli.pie_smoke);

        let ultra = StudioConfig::parse_args(&[
            "--ultra".to_string(),
            "--capture-png".to_string(),
            "shot.png".to_string(),
        ])
        .expect("parse --ultra and --capture-png");
        assert_eq!(ultra.graphics_preset, GraphicsPresetPreference::UltraCinema);
        assert!(ultra.ray_traced_shadows);
        assert_eq!(ultra.capture_png, Some(PathBuf::from("shot.png")));

        let pt = StudioConfig::parse_args(&["--preset".to_string(), "pathtrace".to_string()])
            .expect("parse --preset pathtrace");
        assert_eq!(pt.graphics_preset, GraphicsPresetPreference::PathTracer);
        assert!(pt.ray_traced_shadows);
        assert!(StudioConfig::parse_args(&["--preset".to_string(), "invalid".to_string()]).is_err());
    }
}
