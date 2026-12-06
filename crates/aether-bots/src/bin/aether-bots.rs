//! Headless CLI runner for `aether-bots` suitable for CI pipelines and local QA sweeps.

use aether_bots::{
    install_process_crash_hook, BotRunner, BotRunnerConfig, CrashCaptureConfig, ExitCodePolicy,
    FrontierExplorerPolicy, InputFuzzerPolicy, MockGridWorld, MonotonicClock,
    ObjectiveFollowerPolicy, RandomWalkPolicy, StuckRecoveryMode, SyntheticClock, TickClock,
};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: aether-bots [--preset qa_gauntlet|open_arena|oneway_softlock] [--policy frontier|random|objective|fuzzer] [--seed <u64>] [--ticks <u64>] [--recovery none|spawn|last_safe] [--strict] [--synthetic-ms <f64>] [--report-json <path>] [--report-md <path>] [--crash-dir <dir>]";

#[derive(Debug)]
struct CliArgs {
    preset: String,
    policy: String,
    seed: u64,
    ticks: u64,
    recovery: StuckRecoveryMode,
    strict: bool,
    synthetic_ms: Option<f64>,
    report_json: Option<PathBuf>,
    report_md: Option<PathBuf>,
    crash_dir: Option<PathBuf>,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            preset: "open_arena".to_string(),
            policy: "frontier".to_string(),
            seed: 0x00AE_74E4,
            ticks: 600,
            recovery: StuckRecoveryMode::RespawnLastSafe,
            strict: false,
            synthetic_ms: None,
            report_json: None,
            report_md: None,
            crash_dir: None,
        }
    }
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<CliArgs, String> {
    let mut out = CliArgs::default();
    let mut it = args.into_iter();
    while let Some(flag) = it.next() {
        let mut next_val = |name: &str| it.next().ok_or_else(|| format!("{name} requires a value"));
        match flag.as_str() {
            "--preset" => out.preset = next_val("--preset")?,
            "--policy" => out.policy = next_val("--policy")?,
            "--seed" => {
                let raw = next_val("--seed")?;
                out.seed = raw.parse().map_err(|_| format!("invalid --seed '{raw}'"))?;
            }
            "--ticks" => {
                let raw = next_val("--ticks")?;
                out.ticks = raw
                    .parse()
                    .map_err(|_| format!("invalid --ticks '{raw}'"))?;
            }
            "--recovery" => {
                let raw = next_val("--recovery")?;
                out.recovery = match raw.as_str() {
                    "none" => StuckRecoveryMode::None,
                    "spawn" => StuckRecoveryMode::RespawnSpawn,
                    "last_safe" => StuckRecoveryMode::RespawnLastSafe,
                    _ => return Err(format!("unknown --recovery '{raw}'")),
                };
            }
            "--strict" => out.strict = true,
            "--synthetic-ms" => {
                let raw = next_val("--synthetic-ms")?;
                out.synthetic_ms = Some(
                    raw.parse()
                        .map_err(|_| format!("invalid --synthetic-ms '{raw}'"))?,
                );
            }
            "--report-json" => out.report_json = Some(PathBuf::from(next_val("--report-json")?)),
            "--report-md" => out.report_md = Some(PathBuf::from(next_val("--report-md")?)),
            "--crash-dir" => out.crash_dir = Some(PathBuf::from(next_val("--crash-dir")?)),
            "-h" | "--help" => return Err(USAGE.to_string()),
            other => return Err(format!("unknown argument '{other}'; {USAGE}")),
        }
    }
    Ok(out)
}

fn run_with_policy(
    runner: &BotRunner,
    world: &mut MockGridWorld,
    policy_name: &str,
    clock: &mut dyn TickClock,
) -> Result<aether_bots::PlaytestBotReport, String> {
    match policy_name {
        "frontier" => {
            let mut p = FrontierExplorerPolicy::default();
            Ok(runner.run(world, &mut p, clock))
        }
        "random" => {
            let mut p = RandomWalkPolicy::default();
            Ok(runner.run(world, &mut p, clock))
        }
        "objective" => {
            let mut p = ObjectiveFollowerPolicy::default();
            Ok(runner.run(world, &mut p, clock))
        }
        "fuzzer" => {
            let mut p = InputFuzzerPolicy::default();
            Ok(runner.run(world, &mut p, clock))
        }
        other => Err(format!("unknown --policy '{other}'; {USAGE}")),
    }
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(3);
        }
    };

    let crash_cfg = CrashCaptureConfig {
        report_dir: args.crash_dir.clone(),
        ..CrashCaptureConfig::default()
    };
    if args.crash_dir.is_some() {
        install_process_crash_hook(&crash_cfg);
    }

    let mut world = match args.preset.as_str() {
        "qa_gauntlet" => MockGridWorld::preset_qa_gauntlet(),
        "open_arena" => MockGridWorld::preset_open_arena(),
        "oneway_softlock" => MockGridWorld::preset_one_way_softlock(),
        other => {
            eprintln!("unknown --preset '{other}'; {USAGE}");
            return ExitCode::from(3);
        }
    };

    let config = BotRunnerConfig {
        seed: args.seed,
        ticks: args.ticks,
        recovery_mode: args.recovery,
        crash: crash_cfg,
        exit_policy: if args.strict {
            ExitCodePolicy::strict()
        } else {
            ExitCodePolicy::default()
        },
        ..BotRunnerConfig::default()
    };
    let runner = BotRunner::new(config);

    let mut synth = SyntheticClock::constant(args.synthetic_ms.unwrap_or(16.666_667));
    let mut mono = MonotonicClock::new();
    let clock: &mut dyn TickClock = if args.synthetic_ms.is_some() {
        &mut synth
    } else {
        &mut mono
    };

    let report = match run_with_policy(&runner, &mut world, &args.policy, clock) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(3);
        }
    };

    if let Some(path) = &args.report_json {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = report.to_json_pretty() {
            if let Err(e) = std::fs::write(path, json) {
                eprintln!("failed to write JSON report: {e}");
                return ExitCode::from(3);
            }
        }
    }

    if let Some(path) = &args.report_md {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(path, report.to_markdown()) {
            eprintln!("failed to write Markdown report: {e}");
            return ExitCode::from(3);
        }
    }

    println!(
        "aether-bots scene={} policy={} seed={} ticks={} findings={} coverage={:.1}% exit_code={}",
        report.scene,
        report.policy,
        report.seed,
        report.ticks_executed,
        report.summary.total_findings,
        report.summary.coverage_fraction * 100.0,
        report.exit_code
    );
    ExitCode::from(report.exit_code as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_valid_flags_and_rejects_bad_flags() {
        let a = parse_args(
            [
                "--preset",
                "qa_gauntlet",
                "--policy",
                "fuzzer",
                "--seed",
                "77",
                "--ticks",
                "120",
                "--recovery",
                "last_safe",
                "--strict",
                "--synthetic-ms",
                "16.0",
            ]
            .into_iter()
            .map(String::from),
        )
        .expect("valid args");
        assert_eq!(a.preset, "qa_gauntlet");
        assert_eq!(a.policy, "fuzzer");
        assert_eq!(a.seed, 77);
        assert_eq!(a.ticks, 120);
        assert_eq!(a.recovery, StuckRecoveryMode::RespawnLastSafe);
        assert!(a.strict);
        assert_eq!(a.synthetic_ms, Some(16.0));

        assert!(parse_args(["--unknown"].into_iter().map(String::from)).is_err());
        assert!(parse_args(["--seed", "abc"].into_iter().map(String::from)).is_err());
    }
}
