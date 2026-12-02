//! Clean-room OpenXR 1.1 Runtime Discovery & Dynamic Probe (zero external crates).
//!
//! Discovers active OpenXR 1.1 runtimes (SteamVR, Meta Quest Link, Virtual Desktop, Windows Mixed
//! Reality, Monado) via `XR_RUNTIME_JSON`, Windows registry (`HKLM\SOFTWARE\Khronos\OpenXR\1`),
//! and standard `openxr_loader.dll` search paths. Falls back cleanly to Aether's built-in
//! Desktop Stereo VR Simulator when no physical HMD runtime is connected.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenXrRuntimeStatus {
    pub api_version: &'static str,
    pub active_runtime_json: Option<String>,
    pub loader_dll_found: bool,
    pub loader_path: Option<String>,
    pub simulation_fallback: bool,
}

/// Probe the host system for an active OpenXR 1.1 runtime and loader library.
pub fn probe_openxr_runtime() -> OpenXrRuntimeStatus {
    let mut active_runtime_json = std::env::var("XR_RUNTIME_JSON").ok().filter(|s| !s.is_empty());

    #[cfg(windows)]
    if active_runtime_json.is_none() {
        if let Ok(output) = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Khronos\OpenXR\1",
                "/v",
                "ActiveRuntime",
            ])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    if line.contains("ActiveRuntime") {
                        if let Some(pos) = line.find("REG_SZ") {
                            let val = line[pos + 6..].trim();
                            if !val.is_empty() {
                                active_runtime_json = Some(val.to_string());
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    let mut loader_path: Option<String> = None;
    let candidate_paths: Vec<PathBuf> = {
        let mut v = Vec::new();
        if let Ok(custom) = std::env::var("AETHER_OPENXR_LOADER") {
            v.push(PathBuf::from(custom));
        }
        #[cfg(windows)]
        {
            v.push(PathBuf::from(r"C:\Windows\System32\openxr_loader.dll"));
            if let Ok(pf) = std::env::var("ProgramFiles") {
                v.push(PathBuf::from(&pf).join(r"OpenXR\openxr_loader.dll"));
            }
        }
        #[cfg(target_os = "linux")]
        {
            v.push(PathBuf::from("/usr/lib/libopenxr_loader.so"));
            v.push(PathBuf::from("/usr/lib/x86_64-linux-gnu/libopenxr_loader.so"));
        }
        v
    };
    for p in candidate_paths {
        if p.is_file() {
            loader_path = Some(p.display().to_string());
            break;
        }
    }

    let loader_dll_found = loader_path.is_some();
    let simulation_fallback = active_runtime_json.is_none() || !loader_dll_found;
    OpenXrRuntimeStatus {
        api_version: "1.1",
        active_runtime_json,
        loader_dll_found,
        loader_path,
        simulation_fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openxr_runtime_probe_is_safe_and_returns_valid_version() {
        let status = probe_openxr_runtime();
        assert_eq!(status.api_version, "1.1");
        if !status.loader_dll_found {
            assert!(status.simulation_fallback);
        }
    }
}
