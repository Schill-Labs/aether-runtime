//! `aether-server`: the headless dedicated server.
//!
//! It links `aether-core` (sim + ETAS) and `aether-pak` only: no wgpu, no renderer, no audio
//! device. It reads a server-target pak (`aether-cook --target server`), which carries the scene
//! and gameplay data and collision geometry but no textures, shaders or audio, and runs the same
//! authoritative ETAS server loop the player's `--dedicated-server` mode runs (the loop's source
//! file is shared, see `server_loop`).

#[cfg_attr(test, allow(dead_code))]
mod pak_loader;
// The authoritative loop lives in the player crate. It only needs `aether-core` and the small
// `pak_loader::LoadedPak` below, so it is compiled into this binary directly instead of linking
// the whole player (and with it the renderer).
#[cfg(not(test))]
#[allow(dead_code)] // the client-side half of the shared file is unused by the dedicated server
#[path = "../../aether-player/src/server.rs"]
mod server_loop;

use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
struct Args {
    pak: Option<PathBuf>,
    patches: Vec<PathBuf>,
    bind: Option<SocketAddr>,
    key_hex: Option<String>,
    key_env: Option<String>,
    session_key_hex: Option<String>,
    smoke_frames: Option<u32>,
    freeze_at_tick: Option<u32>,
    report_json: Option<PathBuf>,
    allow_client_world_rpcs: bool,
    crash_dir: Option<PathBuf>,
}

const USAGE: &str = "usage: aether-server --pak <server.apak> [--patch <patch.apak>]... [--bind <addr:port> | --dedicated-server <addr:port>] [--key-hex <64 hex> | --key-env <VAR>] [--session-key-hex <64 hex>] [--smoke-frames <N>] [--freeze-at-tick <N>] [--report-json <path>] [--allow-client-world-rpcs] [--crash-dir <dir>]";

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.into_iter();
    while let Some(flag) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} requires a value"));
        match flag.as_str() {
            "--pak" => a.pak = Some(PathBuf::from(val("--pak")?)),
            "--patch" => a.patches.push(PathBuf::from(val("--patch")?)),
            "--bind" | "--dedicated-server" => {
                let raw = val(&flag)?;
                a.bind = Some(raw.parse().map_err(|e| format!("invalid address '{raw}': {e}"))?);
            }
            "--key-hex" => a.key_hex = Some(val("--key-hex")?),
            "--key-env" => a.key_env = Some(val("--key-env")?),
            "--session-key-hex" => a.session_key_hex = Some(val("--session-key-hex")?),
            "--smoke-frames" => {
                let raw = val("--smoke-frames")?;
                a.smoke_frames = Some(raw.parse().map_err(|_| format!("invalid --smoke-frames '{raw}'"))?);
            }
            "--freeze-at-tick" => {
                let raw = val("--freeze-at-tick")?;
                a.freeze_at_tick = Some(raw.parse().map_err(|_| format!("invalid --freeze-at-tick '{raw}'"))?);
            }
            "--report-json" => a.report_json = Some(PathBuf::from(val("--report-json")?)),
            "--allow-client-world-rpcs" => a.allow_client_world_rpcs = true,
            "--crash-dir" => a.crash_dir = Some(PathBuf::from(val("--crash-dir")?)),
            "-h" | "--help" => return Err(USAGE.to_string()),
            other => return Err(format!("unknown argument '{other}'; {USAGE}")),
        }
    }
    if a.key_hex.is_some() && a.key_env.is_some() {
        return Err("--key-hex and --key-env are mutually exclusive".to_string());
    }
    Ok(a)
}

fn parse_hex32(raw: &str, what: &str) -> Result<[u8; 32], String> {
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

#[cfg(not(test))]
fn run(a: Args) -> Result<(), String> {
    let title_key = match (&a.key_hex, &a.key_env) {
        (Some(h), _) => Some(parse_hex32(h, "--key-hex")?),
        (None, Some(var)) => {
            let v = std::env::var(var).map_err(|_| format!("environment variable '{var}' is not set"))?;
            Some(parse_hex32(&v, "--key-env")?)
        }
        _ => None,
    };
    let session_key = match &a.session_key_hex {
        Some(h) => Some(parse_hex32(h, "--session-key-hex")?),
        None => match std::env::var("AETHER_SESSION_KEY") {
            Ok(v) if !v.trim().is_empty() => Some(parse_hex32(&v, "AETHER_SESSION_KEY")?),
            _ => None,
        },
    };
    let loaded = match &a.pak {
        Some(path) => Some(pak_loader::load(path, &a.patches, title_key.as_ref())?),
        None => None,
    };
    if let Some(l) = &loaded {
        println!(
            "aether-server: pak loaded: {} entries, {} layer(s), scene entities {}",
            l.entry_count,
            l.layers,
            l.scene.entities.len()
        );
    }
    let bind = a.bind.unwrap_or_else(|| "0.0.0.0:7777".parse().expect("static address"));
    let report = server_loop::run_dedicated_server(
        bind,
        session_key,
        a.allow_client_world_rpcs,
        loaded.as_ref(),
        a.smoke_frames,
        a.freeze_at_tick,
        a.report_json.as_deref(),
    )?;
    println!(
        "aether-server ok addr={} ticks={} entities={} tick_us_mean={:.1} tick_us_p95={:.1} hash={}",
        report.local_addr,
        report.ticks_executed,
        report.spawned_entities,
        report.tick_cost_us_mean,
        report.tick_cost_us_p95,
        report.world_hash_hex
    );
    Ok(())
}

#[cfg(not(test))]
fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    aether_crash::install(aether_crash::CrashConfig {
        app_name: "aether-server".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        build_config: if cfg!(debug_assertions) { "development" } else { "shipping" }.to_string(),
        report_dir: args.crash_dir.clone().unwrap_or_else(aether_crash::default_report_dir),
    });
    if let Err(e) = run(args) {
        eprintln!("aether-server error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
fn main() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_player_compatible_flags() {
        let a = p(&["--pak", "s.apak", "--dedicated-server", "127.0.0.1:9", "--patch", "a", "--patch", "b", "--smoke-frames", "3"]).unwrap();
        assert_eq!(a.bind, Some("127.0.0.1:9".parse().unwrap()));
        assert_eq!(a.patches.len(), 2);
        assert_eq!(a.smoke_frames, Some(3));
    }

    #[test]
    fn rejects_unknown_conflicting_and_malformed() {
        assert!(p(&["--nope"]).is_err());
        assert!(p(&["--key-hex", "00", "--key-env", "X"]).is_err());
        assert!(p(&["--bind", "not-an-addr"]).is_err());
        assert!(p(&["--pak"]).is_err());
        assert!(parse_hex32(&"ab".repeat(32), "k").is_ok());
        assert!(parse_hex32("zz", "k").is_err());
    }
}
