fn main() {
    println!("cargo:rerun-if-env-changed=AETHER_AMD_FSR_SDK");
    println!("cargo:rerun-if-changed=native/amd_fsr_dx12.cpp");
    println!("cargo:rerun-if-changed=native/amd_framegen_dx12.cpp");
    println!("cargo:rerun-if-env-changed=AETHER_NVIDIA_DLSS_SDK");
    println!("cargo:rerun-if-env-changed=AETHER_NVIDIA_STREAMLINE_SDK");
    println!("cargo:rerun-if-changed=native/nvidia_framegen_dx12.cpp");
    println!("cargo:rerun-if-changed=native/nvidia_dlss_dx12.cpp");
    println!("cargo:rerun-if-env-changed=AETHER_INTEL_XESS_SDK");
    println!("cargo:rerun-if-changed=native/intel_xess_dx12.cpp");
    println!("cargo:rerun-if-changed=native/intel_framegen_dx12.cpp");
    #[cfg(all(windows, feature = "amd-fsr"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let root = std::path::PathBuf::from(
            std::env::var_os("AETHER_AMD_FSR_SDK")
                .expect("set AETHER_AMD_FSR_SDK to the AMD FSR SDK 2.4 Kits/FidelityFX directory"),
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .define("_WINDOWS", None)
            .include(root.join("api/include"))
            .include(root.join("upscalers/include"))
            .file("native/amd_fsr_dx12.cpp")
            .compile("aether_amd_fsr_dx12");
    }
    #[cfg(all(windows, feature = "amd-fsr-framegen"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let root = std::path::PathBuf::from(
            std::env::var_os("AETHER_AMD_FSR_SDK")
                .expect("set AETHER_AMD_FSR_SDK to the AMD FSR SDK 2.4 Kits/FidelityFX directory"),
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .define("_WINDOWS", None)
            .include(root.join("api/include"))
            .include(root.join("framegeneration/include"))
            .file("native/amd_framegen_dx12.cpp")
            .compile("aether_amd_framegen_dx12");
    }
    #[cfg(all(windows, feature = "nvidia-dlss"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86_64"),
            "DLSS SDK path requires Windows x64"
        );
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ENV").as_deref(),
            Ok("msvc"),
            "DLSS SDK requires MSVC"
        );
        let sdk = std::path::PathBuf::from(
            std::env::var_os("AETHER_NVIDIA_DLSS_SDK")
                .expect("set AETHER_NVIDIA_DLSS_SDK to the NVIDIA DLSS SDK v310.9.16 root"),
        );
        let libraries = sdk.join("lib/Windows_x86_64/x64");
        let static_crt = std::env::var("CARGO_CFG_TARGET_FEATURE")
            .is_ok_and(|features| features.split(',').any(|name| name == "crt-static"));
        let library = if static_crt {
            "nvsdk_ngx_s"
        } else {
            "nvsdk_ngx_d"
        };
        assert!(
            libraries.join(format!("{library}.lib")).is_file(),
            "missing NVIDIA NGX library"
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .static_crt(static_crt)
            .warnings(false)
            .include(sdk.join("include"))
            .file("native/nvidia_dlss_dx12.cpp")
            .compile("aether_nvidia_dlss_dx12");
        println!("cargo:rustc-link-search=native={}", libraries.display());
        println!("cargo:rustc-link-lib=static={library}");
        println!("cargo:rustc-link-lib=shlwapi");
        println!("cargo:rustc-link-lib=advapi32");
    }
    #[cfg(all(windows, feature = "nvidia-dlss-framegen"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86_64"),
            "Streamline SDK requires Windows x64"
        );
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ENV").as_deref(),
            Ok("msvc"),
            "Streamline SDK requires MSVC"
        );
        let sdk = std::path::PathBuf::from(
            std::env::var_os("AETHER_NVIDIA_STREAMLINE_SDK")
                .expect("set AETHER_NVIDIA_STREAMLINE_SDK to the Streamline SDK 2.14.16 root"),
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .warnings(false)
            .include(sdk.join("include"))
            .file("native/nvidia_framegen_dx12.cpp")
            .compile("aether_nvidia_framegen_dx12");
        println!("cargo:rustc-link-lib=dxgi");
        println!("cargo:rustc-link-lib=wintrust");
        println!("cargo:rustc-link-lib=crypt32");
    }
    #[cfg(all(windows, feature = "intel-xess"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86_64"),
            "XeSS SDK path requires Windows x64"
        );
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ENV").as_deref(),
            Ok("msvc"),
            "XeSS SDK requires MSVC"
        );
        let sdk = std::path::PathBuf::from(
            std::env::var_os("AETHER_INTEL_XESS_SDK")
                .expect("set AETHER_INTEL_XESS_SDK to the Intel XeSS SDK 3.0.2 root"),
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .include(sdk.join("inc"))
            .file("native/intel_xess_dx12.cpp")
            .compile("aether_intel_xess_dx12");
    }
    #[cfg(all(windows, feature = "intel-xess-framegen"))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86_64"),
            "XeFG SDK path requires Windows x64"
        );
        assert_eq!(
            std::env::var("CARGO_CFG_TARGET_ENV").as_deref(),
            Ok("msvc"),
            "XeFG SDK requires MSVC"
        );
        let sdk = std::path::PathBuf::from(
            std::env::var_os("AETHER_INTEL_XESS_SDK")
                .expect("set AETHER_INTEL_XESS_SDK to the Intel XeSS SDK 3.0.2 root"),
        );
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .warnings(false)
            .include(sdk.join("inc"))
            .file("native/intel_framegen_dx12.cpp")
            .compile("aether_intel_framegen_dx12");
        println!("cargo:rustc-link-lib=dxgi");
    }
}
