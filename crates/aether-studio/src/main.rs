use aether_studio::{
    run_capture_png, run_headless_ui_test, run_smoke_test, CliMode, StudioApp, StudioConfig,
};

fn main() {
    aether_render::startup::init(false);
    let builder = std::thread::Builder::new()
        .name("aether-studio-main".to_string())
        .stack_size(8 * 1024 * 1024);
    let handle = builder
        .spawn(run_main)
        .expect("spawn aether-studio main thread");
    match handle.join() {
        Ok(code) => {
            if code != 0 {
                std::process::exit(code);
            }
        }
        Err(_) => std::process::exit(1),
    }
}

fn run_main() -> i32 {
    let config = match StudioConfig::parse_env_args() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("aether-studio error: {err}");
            return 1;
        }
    };

    if !matches!(config.mode, CliMode::Help) {
        // The Console panel shows what the engine and the graphics layer report.
        aether_studio::console::capture_process_logs();
    }
    match config.mode {
        CliMode::Help => {
            println!("{}", StudioConfig::usage_text());
            0
        }
        CliMode::SmokeTest => match run_smoke_test(config) {
            Ok(report) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
                );
                0
            }
            Err(err) => {
                eprintln!("aether-studio smoke-test failed: {err}");
                1
            }
        },
        CliMode::HeadlessUiTest => {
            if config.smoke_test {
                if let Err(err) = run_smoke_test(config.clone()) {
                    eprintln!("aether-studio smoke-test failed: {err}");
                    return 1;
                }
            }
            match run_headless_ui_test(config) {
                Ok(report) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
                    );
                    0
                }
                Err(err) => {
                    eprintln!("aether-studio headless-ui-test failed: {err}");
                    1
                }
            }
        }
        CliMode::Interactive => {
            if config.capture_png.is_some() {
                return match run_capture_png(config) {
                    Ok(path) => {
                        println!(
                            "{{\"ok\":true,\"captured_png\":\"{}\"}}",
                            path.to_string_lossy().replace('\\', "\\\\")
                        );
                        0
                    }
                    Err(err) => {
                        eprintln!("aether-studio capture-png failed: {err}");
                        1
                    }
                };
            }
            if config.check_feature.is_some() {
                return match aether_studio::app::run_feature_check(config) {
                    Ok(report) => {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report)
                                .unwrap_or_else(|_| "{}".to_string())
                        );
                        0
                    }
                    Err(err) => {
                        eprintln!("aether-studio license feature check failed: {err}");
                        1
                    }
                };
            }
            let mut app = match StudioApp::new(config) {
                Ok(a) => a,
                Err(err) => {
                    eprintln!("aether-studio init failed: {err}");
                    return 1;
                }
            };
            if let Err(err) = app.run_interactive() {
                eprintln!("aether-studio runtime error: {err}");
                return 1;
            }
            0
        }
    }
}
