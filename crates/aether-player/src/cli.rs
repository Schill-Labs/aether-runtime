use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{compiler_fence, Ordering};

/// 256-bit title decryption key zeroized in memory on drop.
#[derive(Clone)]
pub struct TitleKey([u8; 32]);

impl TitleKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for TitleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TitleKey([REDACTED])")
    }
}

impl Drop for TitleKey {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: `byte` is a valid aligned mutable reference to owned stack/struct memory.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// 256-bit multiplayer session (datagram MAC) key. Not a title decryption key.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionKey([u8; 32]);

impl SessionKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey([REDACTED])")
    }
}

/// Environment variable consulted when `--session-key-hex` is not given.
pub const SESSION_KEY_ENV: &str = "AETHER_SESSION_KEY";

/// Strictly parse a 64-character hex string into a multiplayer session key.
pub fn parse_session_key_hex(hex_str: &str) -> Result<SessionKey, String> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 64 {
        return Err(format!(
            "invalid session key length: expected 64 hexadecimal characters (32 bytes), got {}",
            trimmed.len()
        ));
    }
    let mut out = [0u8; 32];
    for (idx, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0]).ok_or_else(|| {
            format!("invalid hexadecimal character '{}' in session key", chunk[0] as char)
        })?;
        let lo = hex_nibble(chunk[1]).ok_or_else(|| {
            format!("invalid hexadecimal character '{}' in session key", chunk[1] as char)
        })?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(SessionKey(out))
}

/// Build configuration this binary was compiled as: `debug`, `development` or `shipping`.
/// Shipping means no `dev-tools` feature and no debug assertions.
pub const BUILD_CONFIG: &str = if cfg!(feature = "dev-tools") {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "development"
    }
} else {
    "shipping"
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendChoice {
    Auto,
    Dx12,
    Vulkan,
}

#[derive(Clone, Debug)]
pub struct CliConfig {
    pub pak_path: Option<PathBuf>,
    // WEATHER HOOK: optional direct .aether scene, weather front JSON, and evidence capture dir.
    pub scene_path: Option<PathBuf>,
    pub weather_defs_path: Option<PathBuf>,
    pub weather_capture_dir: Option<PathBuf>,
    pub title_key: Option<TitleKey>,
    /// Multiplayer session secret (`--session-key-hex` / `AETHER_SESSION_KEY`).
    pub session_key: Option<SessionKey>,
    /// Optional pinned server static X25519 public key (`--server-pub-hex <64-hex>`).
    pub server_pub_key: Option<[u8; 32]>,
    /// Explicit opt-in to skip server X25519 identity pinning for trusted friends co-op.
    pub insecure_friends_coop: bool,
    /// Per-session server policy opt-in for client world-level RPCs (default `false`: server authority ON).
    pub allow_client_world_rpcs: bool,
    /// Optional server tick at which simulation freezes for deterministic convergence proofs.
    pub freeze_at_tick: Option<u32>,
    /// Network emulation (`--net-profile lan|wan|mobile|harsh|lag=..,jitter=..,loss=..`).
    pub net_profile: Option<aether_core::net_sim::NetConditionProfile>,
    pub dedicated_server: Option<SocketAddr>,
    pub host_addr: Option<SocketAddr>,
    pub connect_addr: Option<SocketAddr>,
    pub player_name: String,
    pub smoke_frames: Option<u32>,
    pub auto_exit_frames: Option<u32>,
    pub auto_script: Option<String>,
    pub report_json: Option<PathBuf>,
    pub backend: BackendChoice,
    pub width: u32,
    pub height: u32,
    pub benchmark_skinned: Option<usize>,
    pub character_showcase: Option<PathBuf>,
    pub choreography: Option<PathBuf>,
    /// `--jiggle-demo <dir>`: render the ponytail character (move, stop, wind) to PNG frames.
    pub jiggle_demo: Option<PathBuf>,
    pub capture_dir: Option<PathBuf>,
    pub character_mode: bool,
    pub ui_demo: bool,
    pub prove_ui_dir: Option<PathBuf>,
    pub open_world_dir: Option<PathBuf>,
    pub world_benchmark_dir: Option<PathBuf>,
    /// `--assert-p99-ms <ms>`: the world benchmark exits non-zero when p99 frame time exceeds this.
    pub assert_p99_ms: Option<f64>,
    /// `--assert-hitches <N>`: the world benchmark exits non-zero when more than N hitch frames occur.
    pub assert_hitches: Option<u32>,
    /// `--quality low|medium|high|ultra|auto` (default auto: picked from the detected GPU).
    pub quality: aether_render::ScalabilityPreset,
    /// `--upscaler auto|tsr|dlss|fsr|xess` and `--upscale-quality native|dlaa|quality|balanced|performance|ultra_performance`.
    pub upscaler: aether_render::UpscalerOverride,
}

#[derive(Clone, Debug)]
pub enum CliAction {
    Help,
    Run(Box<CliConfig>),
}

pub fn usage_text() -> &'static str {
    "Usage: aether-player [--pak <path.apak> | --scene <path.aether> | --open-world <dir>] [--world-benchmark <evidence_dir> [--assert-p99-ms <ms>] [--assert-hitches <N>]] [--weather-defs <path.json>] [--weather-capture-dir <dir>] [--key-hex <64-hex> | --key-env <VAR>] [--dedicated-server <addr> | --host <addr> | --connect <addr>] [--session-key-hex <64-hex>] [--server-pub-hex <64-hex> | --insecure-friends-coop] [--allow-client-world-rpcs] [--freeze-at-tick <N>] [--player-name <name>] [--smoke-frames <N>] [--auto-exit-frames <N>] [--auto-script <host|p1|p2>] [--report-json <path>] [--ui-demo] [--prove-ui <dir>] [--benchmark-skinned <N>] [--character-showcase <dir>] [--choreography <json>] [--jiggle-demo <dir>] [--capture-dir <dir>] [--character-mode] [--dx12 | --vulkan] [--width <W>] [--height <H>] [--startup-timing] [--net-profile <lan|wan|mobile|harsh|lag=ms,jitter=ms,loss=pct>] [--quality <low|medium|high|ultra|auto>] [--upscaler <auto|tsr|dlss|fsr|xess>] [--upscale-quality <native|dlaa|quality|balanced|performance|ultra_performance>] [--help]"
}

pub fn parse_key_hex(hex_str: &str) -> Result<TitleKey, String> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 64 {
        return Err(format!(
            "invalid title key length: expected 64 hexadecimal characters (32 bytes), got {}",
            trimmed.len()
        ));
    }
    let bytes = trimmed.as_bytes();
    let mut out = [0u8; 32];
    for (idx, chunk) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0]).ok_or_else(|| {
            format!(
                "invalid hexadecimal character '{}' in title key",
                chunk[0] as char
            )
        })?;
        let lo = hex_nibble(chunk[1]).ok_or_else(|| {
            format!(
                "invalid hexadecimal character '{}' in title key",
                chunk[1] as char
            )
        })?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(TitleKey(out))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn parse_env_args() -> Result<CliAction, String> {
    parse_args_with_env(std::env::args().skip(1), |name| std::env::var(name).ok())
}

pub fn parse_args_with_env<I, F>(args: I, mut get_env: F) -> Result<CliAction, String>
where
    I: IntoIterator<Item = String>,
    F: FnMut(&str) -> Option<String>,
{
    let mut iter = args.into_iter().peekable();
    if iter.peek().is_none() {
        return Err(format!("missing required arguments; {}", usage_text()));
    }

    let mut pak_path: Option<PathBuf> = None;
    let mut scene_path: Option<PathBuf> = None; // WEATHER HOOK
    let mut weather_defs_path: Option<PathBuf> = None; // WEATHER HOOK
    let mut weather_capture_dir: Option<PathBuf> = None; // WEATHER HOOK
    let mut key_hex: Option<String> = None;
    let mut key_env: Option<String> = None;
    let mut session_key_hex: Option<String> = None;
    let mut server_pub_hex: Option<String> = None;
    let mut insecure_friends_coop = false;
    let mut allow_client_world_rpcs = false;
    let mut freeze_at_tick: Option<u32> = None;
    let mut net_profile: Option<aether_core::net_sim::NetConditionProfile> = None;
    let mut dedicated_server_raw: Option<String> = None;
    let mut host_addr_raw: Option<String> = None;
    let mut connect_addr_raw: Option<String> = None;
    let mut player_name = "Player".to_string();
    let mut smoke_frames: Option<u32> = None;
    let mut auto_exit_frames: Option<u32> = None;
    let mut auto_script: Option<String> = None;
    let mut report_json: Option<PathBuf> = None;
    let mut quality = aether_render::ScalabilityPreset::Auto;
    let mut upscaler = aether_render::UpscalerOverride::default();
    let mut backend = BackendChoice::Auto;
    let mut saw_dx12 = false;
    let mut saw_vulkan = false;
    let mut width: u32 = 1280;
    let mut height: u32 = 720;
    let mut benchmark_skinned: Option<usize> = None;
    let mut character_showcase: Option<PathBuf> = None;
    let mut choreography: Option<PathBuf> = None;
    let mut jiggle_demo: Option<PathBuf> = None;
    let mut capture_dir: Option<PathBuf> = None;
    let mut character_mode = false;
    let mut ui_demo = false;
    let mut prove_ui_dir: Option<PathBuf> = None;
    let mut open_world_dir: Option<PathBuf> = None;
    let mut world_benchmark_dir: Option<PathBuf> = None;
    let mut assert_p99_ms: Option<f64> = None;
    let mut assert_hitches: Option<u32> = None;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(CliAction::Help),
            "--startup-timing" => aether_render::startup::enable(),
            // Development conveniences are compiled out of shipping builds (`--no-default-features`).
            #[cfg(not(feature = "dev-tools"))]
            "--auto-script" | "--freeze-at-tick" | "--benchmark-skinned" | "--character-showcase"
            | "--choreography" | "--jiggle-demo" | "--capture-dir" | "--ui-demo" | "--prove-ui" | "--world-benchmark"
            | "--weather-capture-dir" | "--insecure-friends-coop" => {
                return Err(format!(
                    "{arg} is a development flag and is not part of {BUILD_CONFIG} builds"
                ));
            }
            "--quality" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--quality requires low|medium|high|ultra|auto".to_string())?;
                quality = aether_render::ScalabilityPreset::parse_name(&val)
                    .ok_or_else(|| format!("invalid --quality '{val}'; expected low|medium|high|ultra|auto"))?;
            }
            "--upscaler" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--upscaler requires auto|tsr|dlss|fsr|xess".to_string())?;
                upscaler.mode = Some(
                    aether_render::UpscalerMode::parse_name(&val)
                        .ok_or_else(|| format!("invalid --upscaler '{val}'; expected auto|tsr|dlss|fsr|xess"))?,
                );
            }
            "--upscale-quality" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--upscale-quality requires native|dlaa|quality|balanced|performance|ultra_performance".to_string())?;
                upscaler.quality = Some(aether_render::UpscaleQuality::parse_name(&val).ok_or_else(|| {
                    format!("invalid --upscale-quality '{val}'; expected native|dlaa|quality|balanced|performance|ultra_performance")
                })?);
            }
            "--pak" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--pak requires a path to a .apak archive".to_string())?;
                if val.trim().is_empty() {
                    return Err("--pak path cannot be empty".to_string());
                }
                pak_path = Some(PathBuf::from(val));
            }
            "--scene" => {
                // WEATHER HOOK
                let val = iter
                    .next()
                    .ok_or_else(|| "--scene requires a path to a .aether scene".to_string())?;
                if val.trim().is_empty() {
                    return Err("--scene path cannot be empty".to_string());
                }
                scene_path = Some(PathBuf::from(val));
            }
            "--weather-defs" => {
                // WEATHER HOOK
                let val = iter
                    .next()
                    .ok_or_else(|| "--weather-defs requires a path to a JSON file".to_string())?;
                if val.trim().is_empty() {
                    return Err("--weather-defs path cannot be empty".to_string());
                }
                weather_defs_path = Some(PathBuf::from(val));
            }
            "--weather-capture-dir" => {
                // WEATHER HOOK
                let val = iter
                    .next()
                    .ok_or_else(|| "--weather-capture-dir requires a directory path".to_string())?;
                if val.trim().is_empty() {
                    return Err("--weather-capture-dir cannot be empty".to_string());
                }
                weather_capture_dir = Some(PathBuf::from(val));
            }
            "--key-hex" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--key-hex requires a 64-character hex key".to_string())?;
                key_hex = Some(val);
            }
            "--key-env" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--key-env requires an environment variable name".to_string())?;
                if val.trim().is_empty() {
                    return Err("--key-env variable name cannot be empty".to_string());
                }
                key_env = Some(val);
            }
            "--session-key-hex" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--session-key-hex requires a 64-character hex key".to_string())?;
                session_key_hex = Some(val);
            }
            "--server-pub-hex" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--server-pub-hex requires a 64-character hex public key".to_string())?;
                server_pub_hex = Some(val);
            }
            "--insecure-friends-coop" => {
                insecure_friends_coop = true;
            }
            "--allow-client-world-rpcs" => {
                allow_client_world_rpcs = true;
            }
            "--freeze-at-tick" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--freeze-at-tick requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --freeze-at-tick value '{val}'"))?;
                if parsed == 0 {
                    return Err("--freeze-at-tick must be >= 1".to_string());
                }
                freeze_at_tick = Some(parsed);
            }
            "--net-profile" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--net-profile requires a preset or lag=..,loss=.. list".to_string())?;
                net_profile = aether_core::net_sim::NetConditionProfile::parse(&val)
                    .map_err(|e| format!("invalid --net-profile '{val}': {e}"))?;
            }
            "--dedicated-server" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--dedicated-server requires a host:port address".to_string())?;
                dedicated_server_raw = Some(val);
            }
            "--host" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--host requires a host:port bind address".to_string())?;
                host_addr_raw = Some(val);
            }
            "--connect" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--connect requires a host:port address".to_string())?;
                connect_addr_raw = Some(val);
            }
            "--auto-exit-frames" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--auto-exit-frames requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --auto-exit-frames value '{val}'"))?;
                if parsed == 0 {
                    return Err("--auto-exit-frames must be >= 1".to_string());
                }
                auto_exit_frames = Some(parsed);
            }
            "--auto-script" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--auto-script requires a role (host|p1|p2)".to_string())?;
                if val.trim().is_empty() {
                    return Err("--auto-script cannot be empty".to_string());
                }
                auto_script = Some(val.trim().to_string());
            }
            "--report-json" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--report-json requires a file path".to_string())?;
                if val.trim().is_empty() {
                    return Err("--report-json path cannot be empty".to_string());
                }
                report_json = Some(PathBuf::from(val));
            }
            "--player-name" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--player-name requires a non-empty name".to_string())?;
                if val.trim().is_empty() {
                    return Err("--player-name cannot be empty".to_string());
                }
                player_name = val.trim().to_string();
            }
            "--smoke-frames" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--smoke-frames requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --smoke-frames value '{val}'"))?;
                if parsed == 0 {
                    return Err("--smoke-frames must be >= 1".to_string());
                }
                smoke_frames = Some(parsed);
            }
            "--dx12" => {
                saw_dx12 = true;
                backend = BackendChoice::Dx12;
            }
            "--vulkan" => {
                saw_vulkan = true;
                backend = BackendChoice::Vulkan;
            }
            "--width" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--width requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --width value '{val}'"))?;
                if parsed == 0 {
                    return Err("--width must be >= 1".to_string());
                }
                width = parsed;
            }
            "--height" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--height requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --height value '{val}'"))?;
                if parsed == 0 {
                    return Err("--height must be >= 1".to_string());
                }
                height = parsed;
            }
            "--benchmark-skinned" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--benchmark-skinned requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --benchmark-skinned value '{val}'"))?;
                if parsed == 0 {
                    return Err("--benchmark-skinned must be >= 1".to_string());
                }
                benchmark_skinned = Some(parsed);
            }
            "--character-showcase" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--character-showcase requires an output directory".to_string())?;
                if val.trim().is_empty() {
                    return Err("--character-showcase path cannot be empty".to_string());
                }
                character_showcase = Some(PathBuf::from(val));
            }
            "--jiggle-demo" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--jiggle-demo requires an output directory".to_string())?;
                if val.trim().is_empty() {
                    return Err("--jiggle-demo path cannot be empty".to_string());
                }
                jiggle_demo = Some(PathBuf::from(val));
            }
            "--choreography" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--choreography requires a path to a choreography JSON".to_string())?;
                if val.trim().is_empty() {
                    return Err("--choreography path cannot be empty".to_string());
                }
                choreography = Some(PathBuf::from(val));
            }
            "--capture-dir" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--capture-dir requires an output directory".to_string())?;
                if val.trim().is_empty() {
                    return Err("--capture-dir path cannot be empty".to_string());
                }
                capture_dir = Some(PathBuf::from(val));
            }
            "--character-mode" => {
                character_mode = true;
            }
            "--ui-demo" => {
                ui_demo = true;
            }
            "--prove-ui" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--prove-ui requires an output directory path".to_string())?;
                if val.trim().is_empty() {
                    return Err("--prove-ui path cannot be empty".to_string());
                }
                prove_ui_dir = Some(PathBuf::from(val));
            }
            "--open-world" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--open-world requires a world directory path".to_string())?;
                if val.trim().is_empty() {
                    return Err("--open-world path cannot be empty".to_string());
                }
                open_world_dir = Some(PathBuf::from(val));
            }
            "--world-benchmark" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--world-benchmark requires an evidence output directory".to_string())?;
                if val.trim().is_empty() {
                    return Err("--world-benchmark path cannot be empty".to_string());
                }
                world_benchmark_dir = Some(PathBuf::from(val));
            }
            "--assert-p99-ms" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--assert-p99-ms requires a millisecond value".to_string())?;
                let ms = val
                    .parse::<f64>()
                    .map_err(|_| format!("--assert-p99-ms: '{val}' is not a number"))?;
                if !ms.is_finite() || ms <= 0.0 {
                    return Err("--assert-p99-ms must be a positive number".to_string());
                }
                assert_p99_ms = Some(ms);
            }
            "--assert-hitches" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--assert-hitches requires a maximum hitch count".to_string())?;
                assert_hitches = Some(
                    val.parse::<u32>()
                        .map_err(|_| format!("--assert-hitches: '{val}' is not a whole number"))?,
                );
            }
            other => {
                return Err(format!("invalid argument '{other}'; {}", usage_text()));
            }
        }
    }

    if (assert_p99_ms.is_some() || assert_hitches.is_some()) && world_benchmark_dir.is_none() {
        return Err("--assert-p99-ms / --assert-hitches require --world-benchmark <dir>".to_string());
    }

    if saw_dx12 && saw_vulkan {
        return Err("--dx12 and --vulkan are mutually exclusive".to_string());
    }
    if key_hex.is_some() && key_env.is_some() {
        return Err("--key-hex and --key-env are mutually exclusive".to_string());
    }

    let title_key = if let Some(hex_val) = key_hex {
        Some(parse_key_hex(&hex_val)?)
    } else if let Some(env_name) = key_env {
        let env_val = get_env(&env_name).ok_or_else(|| {
            format!("environment variable '{env_name}' is not set for --key-env")
        })?;
        Some(parse_key_hex(&env_val)?)
    } else {
        None
    };

    let session_key = match session_key_hex {
        Some(hex_val) => Some(parse_session_key_hex(&hex_val)?),
        None => match get_env(SESSION_KEY_ENV) {
            Some(env_val) if !env_val.trim().is_empty() => {
                Some(parse_session_key_hex(&env_val).map_err(|e| format!("{SESSION_KEY_ENV}: {e}"))?)
            }
            _ => None,
        },
    };

    let dedicated_server = if let Some(addr_raw) = dedicated_server_raw {
        let parsed: SocketAddr = addr_raw
            .parse()
            .map_err(|e| format!("invalid --dedicated-server address '{addr_raw}': {e}"))?;
        Some(parsed)
    } else {
        None
    };

    let host_addr = if let Some(addr_raw) = host_addr_raw {
        let parsed: SocketAddr = addr_raw
            .parse()
            .map_err(|e| format!("invalid --host address '{addr_raw}': {e}"))?;
        Some(parsed)
    } else {
        None
    };

    let connect_addr = if let Some(addr_raw) = connect_addr_raw {
        let parsed: SocketAddr = addr_raw
            .parse()
            .map_err(|e| format!("invalid --connect address '{addr_raw}': {e}"))?;
        Some(parsed)
    } else {
        None
    };

    let role_count = usize::from(dedicated_server.is_some())
        + usize::from(host_addr.is_some())
        + usize::from(connect_addr.is_some());
    if role_count > 1 {
        return Err("--dedicated-server, --host, and --connect are mutually exclusive".to_string());
    }

    let has_character_mode = benchmark_skinned.is_some()
        || character_showcase.is_some()
        || choreography.is_some()
        || jiggle_demo.is_some()
        || character_mode;

    if pak_path.is_none()
        && scene_path.is_none()
        && dedicated_server.is_none()
        && host_addr.is_none()
        && connect_addr.is_none()
        && !has_character_mode
        && !ui_demo
        && prove_ui_dir.is_none()
        && open_world_dir.is_none()
    {
        return Err(format!(
            "either --pak <path.apak>, --scene <path.aether>, --dedicated-server <addr>, --host <addr>, --connect <addr>, --benchmark-skinned <N>, --character-showcase <dir>, --choreography <json>, --character-mode, --ui-demo, --prove-ui <dir>, or --open-world <dir> is required; {}",
            usage_text()
        ));
    }

    let server_pub_key = match server_pub_hex {
        Some(hex) => Some(*parse_session_key_hex(&hex)?.as_bytes()),
        None => None,
    };

    if connect_addr.is_some() && server_pub_key.is_none() && !insecure_friends_coop {
        return Err(
            "--connect requires --server-pub-hex <64-hex> to pin the server's X25519 identity key (or pass --insecure-friends-coop to explicitly skip pinning in trusted friends co-op)"
                .to_string(),
        );
    }

    Ok(CliAction::Run(Box::new(CliConfig {
        pak_path,
        scene_path,
        weather_defs_path,
        weather_capture_dir,
        title_key,
        session_key,
        server_pub_key,
        insecure_friends_coop,
        allow_client_world_rpcs,
        freeze_at_tick,
        net_profile,
        dedicated_server,
        host_addr,
        connect_addr,
        player_name,
        smoke_frames,
        auto_exit_frames,
        auto_script,
        report_json,
        quality,
        upscaler,
        backend,
        width,
        height,
        benchmark_skinned,
        character_showcase,
        choreography,
        jiggle_demo,
        capture_dir,
        character_mode,
        ui_demo,
        prove_ui_dir,
        open_world_dir,
        world_benchmark_dir,
        assert_p99_ms,
        assert_hitches,
    })))
}

#[cfg(test)]
mod world_benchmark_flag_tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CliAction, String> {
        parse_args_with_env(args.iter().map(|s| (*s).to_string()), |_| None)
    }

    #[test]
    fn assert_flags_parse_with_world_benchmark() {
        let action = parse(&[
            "--open-world", "w", "--world-benchmark", "out", "--assert-p99-ms", "16.6",
            "--assert-hitches", "10",
        ])
        .expect("valid arguments");
        let CliAction::Run(cfg) = action else {
            panic!("expected a run action");
        };
        assert_eq!(cfg.assert_p99_ms, Some(16.6));
        assert_eq!(cfg.assert_hitches, Some(10));
    }

    #[test]
    fn assert_flags_need_world_benchmark_and_sane_values() {
        assert!(parse(&["--open-world", "w", "--assert-p99-ms", "5"]).is_err());
        assert!(parse(&[
            "--open-world", "w", "--world-benchmark", "o", "--assert-p99-ms", "-1"
        ])
        .is_err());
        assert!(parse(&[
            "--open-world", "w", "--world-benchmark", "o", "--assert-hitches", "x"
        ])
        .is_err());
    }
}
