//! Cross-platform export preflight checks and build staging for Aether Engine.
//!
//! Supports staging deployment layouts, platform manifests, launchers, and
//! deterministic FNV-1a integrity manifests for desktop, web, and mobile targets.

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

/// FNV-1a 64-bit offset basis.
const FNV1A64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Supported target platforms for Aether Engine project exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExportTargetPlatform {
    /// Windows x86_64 desktop (MSVC).
    WindowsX64,
    /// Linux x86_64 desktop (GNU / AppImage).
    LinuxX64,
    /// macOS Apple Silicon arm64 desktop bundle.
    MacOsArm64,
    /// Browser WebGPU + WebAssembly (wasm32).
    WebGpuWasm,
    /// Android arm64-v8a mobile package.
    AndroidArm64,
    /// iOS arm64 mobile bundle.
    IosArm64,
}

impl ExportTargetPlatform {
    /// All supported export target platforms in canonical order.
    pub const ALL: [Self; 6] = [
        Self::WindowsX64,
        Self::LinuxX64,
        Self::MacOsArm64,
        Self::WebGpuWasm,
        Self::AndroidArm64,
        Self::IosArm64,
    ];

    /// Stable kebab-case identifier for CLI flags, manifests, and directory names.
    pub const fn id(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::LinuxX64 => "linux-x64",
            Self::MacOsArm64 => "macos-arm64",
            Self::WebGpuWasm => "webgpu-wasm",
            Self::AndroidArm64 => "android-arm64",
            Self::IosArm64 => "ios-arm64",
        }
    }

    /// Human-readable display name.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::WindowsX64 => "Windows (x86_64)",
            Self::LinuxX64 => "Linux (x86_64)",
            Self::MacOsArm64 => "macOS (Apple Silicon arm64)",
            Self::WebGpuWasm => "WebGPU (WASM32)",
            Self::AndroidArm64 => "Android (arm64-v8a)",
            Self::IosArm64 => "iOS (arm64)",
        }
    }

    /// Primary Rust / LLVM target triple for this platform.
    pub const fn target_triple(self) -> &'static str {
        match self {
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
            Self::MacOsArm64 => "aarch64-apple-darwin",
            Self::WebGpuWasm => "wasm32-unknown-unknown",
            Self::AndroidArm64 => "aarch64-linux-android",
            Self::IosArm64 => "aarch64-apple-ios",
        }
    }

    /// Primary GPU graphics API targeted by this platform.
    pub const fn gpu_api(self) -> &'static str {
        match self {
            Self::WindowsX64 => "Direct3D 12 / Vulkan",
            Self::LinuxX64 => "Vulkan",
            Self::MacOsArm64 => "Metal 3",
            Self::WebGpuWasm => "WebGPU",
            Self::AndroidArm64 => "Vulkan 1.3",
            Self::IosArm64 => "Metal 3",
        }
    }

    /// Preferred GPU texture compression format for cooked assets.
    pub const fn texture_compression(self) -> &'static str {
        match self {
            Self::WindowsX64 => "BC7 / BC6H",
            Self::LinuxX64 => "BC7 / ASTC",
            Self::MacOsArm64 => "BC7 / ASTC",
            Self::WebGpuWasm => "Basis Universal (UASTC)",
            Self::AndroidArm64 => "ASTC 4x4 / ETC2",
            Self::IosArm64 => "ASTC 4x4",
        }
    }

    /// Preferred runtime audio codec for packaged sound banks.
    pub const fn audio_codec(self) -> &'static str {
        match self {
            Self::WindowsX64 => "Opus / PCM",
            Self::LinuxX64 => "Opus / Vorbis",
            Self::MacOsArm64 => "Opus / AAC",
            Self::WebGpuWasm => "Opus (WebAudio)",
            Self::AndroidArm64 => "Opus / OGG",
            Self::IosArm64 => "AAC / Opus",
        }
    }

    /// Executable or runnable package file extension.
    pub const fn executable_ext(self) -> &'static str {
        match self {
            Self::WindowsX64 => ".exe",
            Self::LinuxX64 => "",
            Self::MacOsArm64 => ".app",
            Self::WebGpuWasm => ".wasm",
            Self::AndroidArm64 => ".apk",
            Self::IosArm64 => ".ipa",
        }
    }

    /// Distribution archive extension for shipping builds.
    pub const fn archive_ext(self) -> &'static str {
        match self {
            Self::WindowsX64 => ".zip",
            Self::LinuxX64 => ".tar.gz",
            Self::MacOsArm64 => ".dmg",
            Self::WebGpuWasm => ".zip",
            Self::AndroidArm64 => ".aab",
            Self::IosArm64 => ".ipa",
        }
    }

    /// Whether hardware ray tracing is generally available on this target.
    pub const fn supports_hardware_ray_tracing(self) -> bool {
        matches!(self, Self::WindowsX64 | Self::LinuxX64 | Self::MacOsArm64)
    }

    /// Lossily parses a platform name, alias, or target triple.
    ///
    /// Falls back to [`Self::WindowsX64`] when the input does not match any known target.
    pub fn from_str_lossy(input: &str) -> Self {
        let norm = input.trim().to_ascii_lowercase();
        match norm.as_str() {
            "windows-x64" | "windows" | "win64" | "win" | "x86_64-pc-windows-msvc" => {
                Self::WindowsX64
            }
            "linux-x64" | "linux" | "x86_64-unknown-linux-gnu" => Self::LinuxX64,
            "macos-arm64" | "macos" | "mac" | "darwin" | "osx" | "aarch64-apple-darwin" => {
                Self::MacOsArm64
            }
            "webgpu-wasm" | "webgpu" | "wasm" | "wasm32" | "web" | "wasm32-unknown-unknown" => {
                Self::WebGpuWasm
            }
            "android-arm64" | "android" | "apk" | "aab" | "aarch64-linux-android" => {
                Self::AndroidArm64
            }
            "ios-arm64" | "ios" | "iphone" | "ipad" | "ipa" | "aarch64-apple-ios" => {
                Self::IosArm64
            }
            other => {
                if other.contains("wasm") || other.contains("web") {
                    Self::WebGpuWasm
                } else if other.contains("android") {
                    Self::AndroidArm64
                } else if other.contains("ios") || other.contains("iphone") {
                    Self::IosArm64
                } else if other.contains("mac") || other.contains("darwin") {
                    Self::MacOsArm64
                } else if other.contains("linux") {
                    Self::LinuxX64
                } else {
                    Self::WindowsX64
                }
            }
        }
    }
}

/// Configuration for staging a platform-specific export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportConfig {
    pub project_name: String,
    pub bundle_id: String,
    pub version: String,
    pub target: ExportTargetPlatform,
    pub release_mode: bool,
    pub include_symbols: bool,
    pub enable_ray_tracing: bool,
    pub output_dir: PathBuf,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            project_name: "AetherGame".to_string(),
            bundle_id: "com.aether.game".to_string(),
            version: "0.1.0".to_string(),
            target: ExportTargetPlatform::WindowsX64,
            release_mode: true,
            include_symbols: false,
            enable_ray_tracing: false,
            output_dir: PathBuf::from("dist/windows-x64"),
        }
    }
}

/// Outcome of a single preflight validation check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightCheck {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

/// Metadata for a single file generated during export staging.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedArtifact {
    pub relative_path: String,
    pub bytes: usize,
    pub kind: String,
}

/// Complete report returned after staging a platform export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformExportReport {
    pub ok: bool,
    pub target: ExportTargetPlatform,
    pub project_name: String,
    pub version: String,
    pub preflight_checks: Vec<PreflightCheck>,
    pub artifacts: Vec<ExportedArtifact>,
    pub total_bytes: usize,
    pub build_command: String,
}

/// Computes a deterministic 64-bit FNV-1a digest over `bytes`.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A64_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A64_PRIME);
    }
    hash
}

/// Stateless cross-platform export validator and staging generator.
pub struct PlatformExporter;

impl PlatformExporter {
    /// Runs preflight validation checks for the given export configuration.
    pub fn preflight(cfg: &ExportConfig) -> Vec<PreflightCheck> {
        let mut checks = Vec::with_capacity(5);

        // 1. Project name validation.
        let name_ok = is_valid_project_name(&cfg.project_name);
        checks.push(PreflightCheck {
            name: "project_name".to_string(),
            passed: name_ok,
            message: if name_ok {
                format!("Project name '{}' is valid.", cfg.project_name)
            } else {
                "Project name must be 1..=64 ASCII characters starting with an alphanumeric character and containing no path separators.".to_string()
            },
        });

        // 2. Bundle ID (reverse-DNS) validation.
        let bundle_ok = is_valid_bundle_id(&cfg.bundle_id);
        checks.push(PreflightCheck {
            name: "bundle_id".to_string(),
            passed: bundle_ok,
            message: if bundle_ok {
                format!("Bundle ID '{}' matches reverse-DNS format.", cfg.bundle_id)
            } else {
                "Bundle ID must be reverse-DNS (at least two dot-separated segments, e.g. 'com.studio.game').".to_string()
            },
        });

        // 3. Semver-ish version validation.
        let version_ok = is_valid_semver_ish(&cfg.version);
        checks.push(PreflightCheck {
            name: "version".to_string(),
            passed: version_ok,
            message: if version_ok {
                format!("Version '{}' is valid semver.", cfg.version)
            } else {
                "Version must follow MAJOR.MINOR.PATCH (optional -prerelease/+build suffix)."
                    .to_string()
            },
        });

        // 4. Ray tracing support note on mobile/web vs desktop.
        let rt_message = if cfg.enable_ray_tracing {
            if cfg.target.supports_hardware_ray_tracing() {
                format!(
                    "Hardware ray tracing enabled for {} ({}).",
                    cfg.target.display_name(),
                    cfg.target.gpu_api()
                )
            } else {
                format!(
                    "Note: {} ({}) lacks guaranteed hardware ray tracing; runtime will fall back to software/hybrid GI.",
                    cfg.target.display_name(),
                    cfg.target.gpu_api()
                )
            }
        } else {
            format!(
                "Ray tracing disabled; standard raster pipeline selected for {}.",
                cfg.target.gpu_api()
            )
        };
        checks.push(PreflightCheck {
            name: "ray_tracing".to_string(),
            passed: true,
            message: rt_message,
        });

        // 5. Target triple & toolchain metadata check.
        let triple = cfg.target.target_triple();
        let triple_ok = !triple.is_empty();
        checks.push(PreflightCheck {
            name: "target_triple".to_string(),
            passed: triple_ok,
            message: format!(
                "Target '{}' ({}) uses {}, textures: {}, audio: {}.",
                cfg.target.id(),
                triple,
                cfg.target.gpu_api(),
                cfg.target.texture_compression(),
                cfg.target.audio_codec()
            ),
        });

        checks
    }

    /// Constructs the recommended build command for `cfg`.
    pub fn build_command(cfg: &ExportConfig) -> String {
        let profile_flag = if cfg.release_mode { " --release" } else { "" };
        let rt_flag = if cfg.enable_ray_tracing && cfg.target.supports_hardware_ray_tracing() {
            " --features ray-tracing"
        } else {
            ""
        };
        let triple = cfg.target.target_triple();
        match cfg.target {
            ExportTargetPlatform::WebGpuWasm => {
                format!(
                    "cargo build -p aether-player --target {triple}{profile_flag}{rt_flag} && wasm-bindgen --target web"
                )
            }
            ExportTargetPlatform::AndroidArm64 => {
                format!("cargo ndk -t arm64-v8a build -p aether-player{profile_flag}{rt_flag}")
            }
            _ => {
                format!("cargo build -p aether-player --target {triple}{profile_flag}{rt_flag}")
            }
        }
    }

    /// Stages all platform-specific files and `export_manifest.json` into `cfg.output_dir`.
    pub fn stage_export(cfg: &ExportConfig) -> Result<PlatformExportReport, String> {
        let preflight_checks = Self::preflight(cfg);
        let failed: Vec<&str> = preflight_checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.name.as_str())
            .collect();
        if !failed.is_empty() {
            return Err(format!(
                "Preflight failed for check(s): {}",
                failed.join(", ")
            ));
        }

        if cfg.output_dir.as_os_str().is_empty() {
            return Err("Output directory must not be empty.".to_string());
        }

        fs::create_dir_all(&cfg.output_dir).map_err(|e| {
            format!(
                "Failed to create output directory '{}': {e}",
                cfg.output_dir.display()
            )
        })?;

        let slug = sanitize_slug(&cfg.project_name);
        let staged_files = generate_target_files(cfg, &slug)?;

        let mut artifacts = Vec::with_capacity(staged_files.len() + 1);
        let mut manifest_entries = Vec::with_capacity(staged_files.len());

        for (relative_path, kind, content) in staged_files {
            write_staged_file(&cfg.output_dir, &relative_path, content.as_bytes())?;
            let bytes = content.len();
            let digest = format!("{:016x}", fnv1a64(content.as_bytes()));
            manifest_entries.push(json!({
                "relative_path": relative_path,
                "kind": kind,
                "bytes": bytes,
                "fnv1a64": digest,
            }));
            artifacts.push(ExportedArtifact {
                relative_path,
                bytes,
                kind,
            });
        }

        let build_command = Self::build_command(cfg);
        let manifest_json = json!({
            "schema_version": 1,
            "project_name": cfg.project_name,
            "bundle_id": cfg.bundle_id,
            "version": cfg.version,
            "target": {
                "id": cfg.target.id(),
                "display_name": cfg.target.display_name(),
                "triple": cfg.target.target_triple(),
                "gpu_api": cfg.target.gpu_api(),
                "texture_compression": cfg.target.texture_compression(),
                "audio_codec": cfg.target.audio_codec(),
                "executable_ext": cfg.target.executable_ext(),
                "archive_ext": cfg.target.archive_ext(),
            },
            "release_mode": cfg.release_mode,
            "include_symbols": cfg.include_symbols,
            "enable_ray_tracing": cfg.enable_ray_tracing,
            "build_command": build_command,
            "artifacts": manifest_entries,
        });

        let manifest_str = serde_json::to_string_pretty(&manifest_json)
            .map_err(|e| format!("Failed to serialize export_manifest.json: {e}"))?;
        let manifest_rel = "export_manifest.json".to_string();
        write_staged_file(&cfg.output_dir, &manifest_rel, manifest_str.as_bytes())?;
        artifacts.push(ExportedArtifact {
            relative_path: manifest_rel,
            bytes: manifest_str.len(),
            kind: "manifest".to_string(),
        });

        let total_bytes = artifacts.iter().map(|a| a.bytes).sum();

        Ok(PlatformExportReport {
            ok: true,
            target: cfg.target,
            project_name: cfg.project_name.clone(),
            version: cfg.version.clone(),
            preflight_checks,
            artifacts,
            total_bytes,
            build_command,
        })
    }
}

fn generate_target_files(
    cfg: &ExportConfig,
    slug: &str,
) -> Result<Vec<(String, String, String)>, String> {
    let xml_name = escape_xml(&cfg.project_name);
    let xml_bundle = escape_xml(&cfg.bundle_id);
    let xml_version = escape_xml(&cfg.version);
    let rt_flag = if cfg.enable_ray_tracing && cfg.target.supports_hardware_ray_tracing() {
        "1"
    } else {
        "0"
    };
    let build_profile = if cfg.release_mode { "release" } else { "debug" };

    let files = match cfg.target {
        ExportTargetPlatform::WindowsX64 => {
            let launch_cmd = format!(
                "@echo off\r\n\
                 setlocal\r\n\
                 set AETHER_PROJECT={slug}\r\n\
                 set AETHER_PROFILE={build_profile}\r\n\
                 set AETHER_RAY_TRACING={rt_flag}\r\n\
                 \"%~dp0{slug}.exe\" %*\r\n\
                 endlocal\r\n"
            );
            let win_ver = normalize_windows_version(&cfg.version);
            let manifest = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\">\n\
                   <assemblyIdentity version=\"{win_ver}\" processorArchitecture=\"amd64\" name=\"{xml_bundle}\" type=\"win32\"/>\n\
                   <description>{xml_name}</description>\n\
                   <trustInfo xmlns=\"urn:schemas-microsoft-com:asm.v3\">\n\
                     <security>\n\
                       <requestedPrivileges>\n\
                         <requestedExecutionLevel level=\"asInvoker\" uiAccess=\"false\"/>\n\
                       </requestedPrivileges>\n\
                     </security>\n\
                   </trustInfo>\n\
                   <application xmlns=\"urn:schemas-microsoft-com:asm.v3\">\n\
                     <windowsSettings>\n\
                       <dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2</dpiAwareness>\n\
                     </windowsSettings>\n\
                   </application>\n\
                 </assembly>\n"
            );
            vec![
                ("LaunchGame.cmd".to_string(), "launcher".to_string(), launch_cmd),
                (
                    "aether_app.manifest".to_string(),
                    "platform_manifest".to_string(),
                    manifest,
                ),
            ]
        }
        ExportTargetPlatform::LinuxX64 => {
            let app_run = format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 HERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\n\
                 export AETHER_PROFILE=\"{build_profile}\"\n\
                 export AETHER_RAY_TRACING=\"{rt_flag}\"\n\
                 exec \"$HERE/usr/bin/{slug}\" \"$@\"\n"
            );
            let desktop = format!(
                "[Desktop Entry]\n\
                 Type=Application\n\
                 Name={}\n\
                 Exec={slug}\n\
                 Icon={slug}\n\
                 Categories=Game;\n\
                 Terminal=false\n\
                 X-Aether-Version={}\n",
                cfg.project_name, cfg.version
            );
            vec![
                ("AppRun".to_string(), "launcher".to_string(), app_run),
                (
                    format!("{slug}.desktop"),
                    "desktop_entry".to_string(),
                    desktop,
                ),
            ]
        }
        ExportTargetPlatform::MacOsArm64 => {
            let info_plist = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                 <plist version=\"1.0\">\n\
                 <dict>\n\
                   <key>CFBundleName</key>\n\
                   <string>{xml_name}</string>\n\
                   <key>CFBundleDisplayName</key>\n\
                   <string>{xml_name}</string>\n\
                   <key>CFBundleIdentifier</key>\n\
                   <string>{xml_bundle}</string>\n\
                   <key>CFBundleVersion</key>\n\
                   <string>{xml_version}</string>\n\
                   <key>CFBundleShortVersionString</key>\n\
                   <string>{xml_version}</string>\n\
                   <key>CFBundleExecutable</key>\n\
                   <string>{slug}</string>\n\
                   <key>CFBundlePackageType</key>\n\
                   <string>APPL</string>\n\
                   <key>LSMinimumSystemVersion</key>\n\
                   <string>14.0</string>\n\
                   <key>NSHighResolutionCapable</key>\n\
                   <true/>\n\
                 </dict>\n\
                 </plist>\n"
            );
            let run_sh = format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 HERE=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
                 export AETHER_PROFILE=\"{build_profile}\"\n\
                 export AETHER_RAY_TRACING=\"{rt_flag}\"\n\
                 exec \"$HERE/{slug}.app/Contents/MacOS/{slug}\" \"$@\"\n"
            );
            vec![
                (
                    format!("{slug}.app/Contents/Info.plist"),
                    "platform_manifest".to_string(),
                    info_plist,
                ),
                ("run_macos.sh".to_string(), "launcher".to_string(), run_sh),
            ]
        }
        ExportTargetPlatform::WebGpuWasm => {
            let index_html = format!(
                "<!doctype html>\n\
                 <html lang=\"en\">\n\
                 <head>\n\
                   <meta charset=\"utf-8\" />\n\
                   <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n\
                   <title>{xml_name}</title>\n\
                   <style>html,body,canvas{{margin:0;width:100%;height:100%;background:#0b0e14;overflow:hidden;}}</style>\n\
                 </head>\n\
                 <body>\n\
                   <canvas id=\"aether-canvas\"></canvas>\n\
                   <script type=\"module\" src=\"./aether_webgpu_boot.js\"></script>\n\
                 </body>\n\
                 </html>\n"
            );
            let boot_js = format!(
                "// Aether WebGPU WASM bootstrap for {slug} v{}\n\
                 export async function bootAether() {{\n\
                   if (!navigator.gpu) {{\n\
                     throw new Error('WebGPU is not supported in this browser.');\n\
                   }}\n\
                   const adapter = await navigator.gpu.requestAdapter({{ powerPreference: 'high-performance' }});\n\
                   if (!adapter) {{\n\
                     throw new Error('Failed to acquire WebGPU adapter.');\n\
                   }}\n\
                   const device = await adapter.requestDevice();\n\
                   const canvas = document.getElementById('aether-canvas');\n\
                   const context = canvas.getContext('webgpu');\n\
                   context.configure({{ device, format: navigator.gpu.getPreferredCanvasFormat(), alphaMode: 'opaque' }});\n\
                   return {{ adapter, device, context, wasmModule: './{slug}.wasm' }};\n\
                 }}\n\
                 bootAether().catch((err) => console.error('Aether boot failed:', err));\n",
                cfg.version
            );
            vec![
                ("index.html".to_string(), "web_entry".to_string(), index_html),
                (
                    "aether_webgpu_boot.js".to_string(),
                    "web_bootstrap".to_string(),
                    boot_js,
                ),
            ]
        }
        ExportTargetPlatform::AndroidArm64 => {
            let android_manifest = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
                 <manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\
                     package=\"{xml_bundle}\">\n\
                   <uses-permission android:name=\"android.permission.INTERNET\" />\n\
                   <uses-feature android:name=\"android.hardware.vulkan.level\" android:version=\"1\" android:required=\"true\" />\n\
                   <application android:label=\"{xml_name}\" android:hasCode=\"false\">\n\
                     <activity android:name=\"android.app.NativeActivity\" android:exported=\"true\"\n\
                         android:configChanges=\"orientation|keyboardHidden|screenSize\">\n\
                       <meta-data android:name=\"android.app.lib_name\" android:value=\"{slug}\" />\n\
                       <intent-filter>\n\
                         <action android:name=\"android.intent.action.MAIN\" />\n\
                         <category android:name=\"android.intent.category.LAUNCHER\" />\n\
                       </intent-filter>\n\
                     </activity>\n\
                   </application>\n\
                 </manifest>\n"
            );
            let gradle = format!(
                "plugins {{\n\
                     id(\"com.android.application\")\n\
                 }}\n\
                 \n\
                 android {{\n\
                     namespace = \"{bundle}\"\n\
                     compileSdk = 35\n\
                     defaultConfig {{\n\
                         applicationId = \"{bundle}\"\n\
                         minSdk = 29\n\
                         targetSdk = 35\n\
                         versionCode = 1\n\
                         versionName = \"{version}\"\n\
                         ndk {{ abiFilters += \"arm64-v8a\" }}\n\
                     }}\n\
                     buildTypes {{\n\
                         getByName(\"{build_profile}\") {{\n\
                             isMinifyEnabled = {minify}\n\
                         }}\n\
                     }}\n\
                 }}\n",
                bundle = cfg.bundle_id,
                version = cfg.version,
                minify = cfg.release_mode,
            );
            vec![
                (
                    "AndroidManifest.xml".to_string(),
                    "platform_manifest".to_string(),
                    android_manifest,
                ),
                (
                    "build.gradle.kts".to_string(),
                    "build_script".to_string(),
                    gradle,
                ),
            ]
        }
        ExportTargetPlatform::IosArm64 => {
            let ios_plist = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                 <plist version=\"1.0\">\n\
                 <dict>\n\
                   <key>CFBundleDisplayName</key>\n\
                   <string>{xml_name}</string>\n\
                   <key>CFBundleIdentifier</key>\n\
                   <string>{xml_bundle}</string>\n\
                   <key>CFBundleVersion</key>\n\
                   <string>{xml_version}</string>\n\
                   <key>CFBundleShortVersionString</key>\n\
                   <string>{xml_version}</string>\n\
                   <key>MinimumOSVersion</key>\n\
                   <string>17.0</string>\n\
                   <key>UIRequiredDeviceCapabilities</key>\n\
                   <array>\n\
                     <string>arm64</string>\n\
                     <string>metal</string>\n\
                   </array>\n\
                 </dict>\n\
                 </plist>\n"
            );
            let metal_pipeline = serde_json::to_string_pretty(&json!({
                "project": cfg.project_name,
                "bundle_id": cfg.bundle_id,
                "gpu_api": cfg.target.gpu_api(),
                "texture_compression": cfg.target.texture_compression(),
                "audio_codec": cfg.target.audio_codec(),
                "release_mode": cfg.release_mode,
                "include_symbols": cfg.include_symbols,
                "hardware_ray_tracing": false,
                "requested_ray_tracing": cfg.enable_ray_tracing,
                "shader_language_version": "Metal3.1",
            }))
            .map_err(|e| format!("Failed to serialize metal_pipeline.json: {e}"))?;
            vec![
                (
                    "Info.plist".to_string(),
                    "platform_manifest".to_string(),
                    ios_plist,
                ),
                (
                    "metal_pipeline.json".to_string(),
                    "pipeline_config".to_string(),
                    metal_pipeline,
                ),
            ]
        }
    };

    Ok(files)
}

fn write_staged_file(output_dir: &Path, relative_path: &str, data: &[u8]) -> Result<(), String> {
    let dest = output_dir.join(relative_path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;
    }
    fs::write(&dest, data).map_err(|e| format!("Failed to write '{}': {e}", dest.display()))
}

fn is_valid_project_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name.contains("..") {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
}

fn is_valid_bundle_id(bundle_id: &str) -> bool {
    let segments: Vec<&str> = bundle_id.split('.').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.iter().all(|seg| {
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        first.is_ascii_alphabetic()
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

fn is_valid_semver_ish(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u32>().is_ok())
}

fn normalize_windows_version(version: &str) -> String {
    let core = version.split(['-', '+']).next().unwrap_or("0.1.0");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() == 3 {
        format!("{}.{}.{}.0", parts[0], parts[1], parts[2])
    } else {
        "0.1.0.0".to_string()
    }
}

fn sanitize_slug(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "aether_platform_export_{label}_{}_{}_{}",
                std::process::id(),
                nanos,
                seq
            ));
            fs::create_dir_all(&path).expect("create unique temp dir");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn target_platform_metadata_and_lossy_parsing() {
        assert_eq!(ExportTargetPlatform::ALL.len(), 6);
        for target in ExportTargetPlatform::ALL {
            assert!(!target.id().is_empty());
            assert!(!target.display_name().is_empty());
            assert!(!target.gpu_api().is_empty());
            assert!(!target.texture_compression().is_empty());
            assert!(!target.audio_codec().is_empty());
            assert!(!target.archive_ext().is_empty());
            assert_eq!(ExportTargetPlatform::from_str_lossy(target.id()), target);
            assert_eq!(
                ExportTargetPlatform::from_str_lossy(target.target_triple()),
                target
            );
        }
        assert_eq!(
            ExportTargetPlatform::from_str_lossy("mac"),
            ExportTargetPlatform::MacOsArm64
        );
        assert_eq!(
            ExportTargetPlatform::from_str_lossy("wasm"),
            ExportTargetPlatform::WebGpuWasm
        );
        assert_eq!(
            ExportTargetPlatform::from_str_lossy("unknown-platform"),
            ExportTargetPlatform::WindowsX64
        );
    }

    #[test]
    fn preflight_validates_config_and_reports_mobile_rt_note() {
        let mut cfg = ExportConfig {
            target: ExportTargetPlatform::AndroidArm64,
            enable_ray_tracing: true,
            ..ExportConfig::default()
        };
        let checks = PlatformExporter::preflight(&cfg);
        assert!(checks.iter().all(|c| c.passed));
        let rt = checks.iter().find(|c| c.name == "ray_tracing").unwrap();
        assert!(rt.message.contains("fall back"));

        cfg.project_name = "../bad".to_string();
        cfg.bundle_id = "invalid".to_string();
        cfg.version = "v1".to_string();
        let bad_checks = PlatformExporter::preflight(&cfg);
        assert!(!bad_checks.iter().find(|c| c.name == "project_name").unwrap().passed);
        assert!(!bad_checks.iter().find(|c| c.name == "bundle_id").unwrap().passed);
        assert!(!bad_checks.iter().find(|c| c.name == "version").unwrap().passed);
    }

    #[test]
    fn stage_export_all_six_targets_and_verify_manifest_hashes() {
        let temp = TempDirGuard::new("all_targets");

        for target in ExportTargetPlatform::ALL {
            let out_dir = temp.path.join(target.id());
            let cfg = ExportConfig {
                project_name: "StarForge".to_string(),
                bundle_id: "com.aether.starforge".to_string(),
                version: "1.2.3".to_string(),
                target,
                release_mode: true,
                include_symbols: true,
                enable_ray_tracing: true,
                output_dir: out_dir.clone(),
            };

            let report = PlatformExporter::stage_export(&cfg)
                .unwrap_or_else(|e| panic!("stage_export failed for {}: {e}", target.id()));

            assert!(report.ok);
            assert_eq!(report.target, target);
            assert_eq!(report.project_name, "StarForge");
            assert_eq!(report.version, "1.2.3");
            assert!(!report.build_command.is_empty());
            assert!(report.artifacts.len() >= 3);

            let expected_paths: &[&str] = match target {
                ExportTargetPlatform::WindowsX64 => {
                    &["LaunchGame.cmd", "aether_app.manifest", "export_manifest.json"]
                }
                ExportTargetPlatform::LinuxX64 => {
                    &["AppRun", "StarForge.desktop", "export_manifest.json"]
                }
                ExportTargetPlatform::MacOsArm64 => &[
                    "StarForge.app/Contents/Info.plist",
                    "run_macos.sh",
                    "export_manifest.json",
                ],
                ExportTargetPlatform::WebGpuWasm => {
                    &["index.html", "aether_webgpu_boot.js", "export_manifest.json"]
                }
                ExportTargetPlatform::AndroidArm64 => &[
                    "AndroidManifest.xml",
                    "build.gradle.kts",
                    "export_manifest.json",
                ],
                ExportTargetPlatform::IosArm64 => &[
                    "Info.plist",
                    "metal_pipeline.json",
                    "export_manifest.json",
                ],
            };

            let mut summed_bytes = 0usize;
            for rel in expected_paths {
                let full_path = out_dir.join(rel);
                assert!(
                    full_path.is_file(),
                    "expected file '{}' to exist for {}",
                    full_path.display(),
                    target.id()
                );
                let data = fs::read(&full_path).expect("read staged file");
                assert!(
                    !data.is_empty(),
                    "expected file '{}' to be non-empty",
                    full_path.display()
                );
                summed_bytes += data.len();
            }
            assert_eq!(report.total_bytes, summed_bytes);

            // Verify export_manifest.json parses and its FNV-1a hashes match disk bytes.
            let manifest_bytes = fs::read(out_dir.join("export_manifest.json"))
                .expect("read export_manifest.json");
            let manifest_val: serde_json::Value =
                serde_json::from_slice(&manifest_bytes).expect("parse export_manifest.json");
            let entries = manifest_val["artifacts"]
                .as_array()
                .expect("manifest artifacts array");
            assert_eq!(entries.len(), expected_paths.len() - 1);
            for entry in entries {
                let rel = entry["relative_path"].as_str().expect("relative_path str");
                let recorded_hash = entry["fnv1a64"].as_str().expect("fnv1a64 str");
                let disk_bytes = fs::read(out_dir.join(rel)).expect("read artifact bytes");
                let actual_hash = format!("{:016x}", fnv1a64(&disk_bytes));
                assert_eq!(recorded_hash, actual_hash);
            }
        }
    }
}
