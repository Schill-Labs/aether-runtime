fn main() {
    println!("cargo:rerun-if-env-changed=AETHER_AMD_FSR_SDK");
    println!("cargo:rerun-if-changed=native/amd_fsr_dx12.cpp");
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
}
