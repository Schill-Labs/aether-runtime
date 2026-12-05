#![allow(clippy::field_reassign_with_default)]
//! End-to-end tests of the native plugin tier: the sample plugin (built here with `rustc` against
//! the SDK) is discovered, activated, ticked, called through its tools, permission-checked,
//! hot reloaded with its state preserved, signed/tampered and unloaded.

use aether_core::plugin::manifest::{current_os, native_lib_extension};
use aether_core::plugin::package::sign_package;
use aether_core::plugin::sign::{ed25519_public_key, hex_encode};
use aether_core::plugin::{
    PluginInfo, PluginRegistry, PluginTarget, ProjectPluginSettings, MANIFEST_FILE,
};
use aether_core::world_doc::UnifiedScene;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

struct Built {
    dir: PathBuf,
    v1: PathBuf,
    v2: PathBuf,
}

fn lib_name(stem: &str) -> String {
    format!("{stem}.{}", native_lib_extension(current_os()))
}

fn rustc(args: &[&str], envs: &[(&str, &str)]) {
    let mut cmd = Command::new("rustc");
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run rustc");
    assert!(out.status.success(), "rustc {args:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
}

/// Build the SDK rlib and the sample plugin twice (tags v1/v2), once per test process.
fn built() -> &'static Built {
    static BUILT: OnceLock<Built> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("aether_sdk_it_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = repo_root();
        let sdk_src = root.join("crates/aether-plugin-sdk/src/lib.rs");
        let rlib = dir.join("libaether_plugin_sdk.rlib");
        rustc(
            &["--crate-type", "rlib", "--crate-name", "aether_plugin_sdk", "--edition", "2021", "-C", "opt-level=1",
              sdk_src.to_str().unwrap(), "-o", rlib.to_str().unwrap()],
            &[],
        );
        let sample_src = root.join("examples/plugins/sample-native/src/lib.rs");
        let extern_arg = format!("aether_plugin_sdk={}", rlib.display());
        let mut outs = Vec::new();
        for tag in ["v1", "v2"] {
            let out = dir.join(format!("sample_{tag}")).join(lib_name("sample_native"));
            std::fs::create_dir_all(out.parent().unwrap()).unwrap();
            rustc(
                &["--crate-type", "cdylib", "--crate-name", "sample_native", "--edition", "2021", "-C", "opt-level=1",
                  sample_src.to_str().unwrap(), "--extern", &extern_arg, "-L", dir.to_str().unwrap(),
                  "-o", out.to_str().unwrap()],
                &[("SAMPLE_BUILD_TAG", tag)],
            );
            outs.push(out);
        }
        let v2 = outs.pop().unwrap();
        let v1 = outs.pop().unwrap();
        Built { dir, v1, v2 }
    })
}

/// The libraries are not thread-safe to rebuild concurrently with loading in other tests, and
/// tests share the artifacts directory read-only, so each test installs its own copy.
fn install(project: &Path, which: &Path, caps: &[&str]) -> PathBuf {
    let plugin_dir = project.join("plugins/aether.sample.native");
    let bin = plugin_dir.join("bin").join(current_os());
    std::fs::create_dir_all(&bin).unwrap();
    let lib = bin.join(lib_name("sample_native"));
    std::fs::copy(which, &lib).unwrap();
    let caps_json: Vec<String> = caps.iter().map(|c| format!("\"{c}\"")).collect();
    std::fs::write(
        plugin_dir.join(MANIFEST_FILE),
        format!(
            r#"{{"id":"aether.sample.native","version":"1.0.0","kind":"native","engine":">=0.1, <1",
                "modules":[{{"name":"runtime","kind":"runtime","entry":"bin/{{platform}}/sample_native"}}],
                "capabilities":[{}]}}"#,
            caps_json.join(",")
        ),
    )
    .unwrap();
    lib
}

fn temp_project(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("aether_sdk_proj_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

const ALL_CAPS: [&str; 5] = ["systems.register", "tools.register", "assets.import", "world.read", "world.write"];

fn dev_registry(project: &Path) -> PluginRegistry {
    let mut reg = PluginRegistry::new(PluginTarget::Editor);
    reg.set_project_dir(project).unwrap();
    let mut s = ProjectPluginSettings::default();
    s.allow_unsigned = true;
    reg.set_settings(s);
    reg
}

fn info(reg: &PluginRegistry) -> PluginInfo {
    reg.list().into_iter().find(|p| p.id == "aether.sample.native").expect("sample plugin listed")
}

#[test]
fn abi_matches_host() {
    use aether_core::plugin::abi as host;
    use std::mem::{offset_of, size_of};
    assert_eq!(size_of::<aether_plugin_sdk::AetherHostV2>(), size_of::<host::AetherHostV2>());
    assert_eq!(size_of::<aether_plugin_sdk::AetherPluginV2>(), size_of::<host::AetherPluginV2>());
    macro_rules! same_offsets {
        ($sdk:ty, $core:ty, $($f:ident),+) => {$(
            assert_eq!(offset_of!($sdk, $f), offset_of!($core, $f), stringify!($f));
        )+};
    }
    same_offsets!(aether_plugin_sdk::AetherHostV2, host::AetherHostV2, struct_size, abi_version, ctx, log, output,
        register_system, register_tool, register_importer, world_entity_count, world_find_entity,
        world_get_position, world_spawn_entity, world_set_position, world_get_scalar, world_set_scalar);
    same_offsets!(aether_plugin_sdk::AetherPluginV2, host::AetherPluginV2, struct_size, abi_version, id, version,
        author, capabilities_mask, create, destroy, tick, status, save_state, load_state);
    assert_eq!(aether_plugin_sdk::ABI_VERSION, host::AETHER_PLUGIN_ABI_VERSION);
    let summary: std::collections::BTreeMap<_, _> = host::abi_layout_summary().into_iter().collect();
    assert_eq!(summary["AetherHostV2.size"], size_of::<aether_plugin_sdk::AetherHostV2>());
    for (code, name) in [
        (aether_plugin_sdk::HOST_ERR_DENIED, host::HOST_ERR_DENIED),
        (aether_plugin_sdk::HOST_ERR_NO_WORLD, host::HOST_ERR_NO_WORLD),
        (aether_plugin_sdk::HOST_ERR_INVALID, host::HOST_ERR_INVALID),
        (aether_plugin_sdk::HOST_ERR_NOT_FOUND, host::HOST_ERR_NOT_FOUND),
        (aether_plugin_sdk::HOST_ERR_FAULTED, host::HOST_ERR_FAULTED),
        (aether_plugin_sdk::HOST_ERR_REJECTED, host::HOST_ERR_REJECTED),
    ] {
        assert_eq!(code, name);
    }
}

#[test]
fn native_plugin_loads_ticks_permissions_hot_reload_and_unload() {
    let b = built();
    let project = temp_project("lifecycle");
    let lib = install(&project, &b.v1, &ALL_CAPS);
    let mut reg = dev_registry(&project);
    assert_eq!(reg.discover_dir(&project.join("plugins")), vec![Ok("aether.sample.native".to_string())]);
    let report = reg.activate();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.activated, vec!["aether.sample.native"]);

    let p = info(&reg);
    assert_eq!((p.state.as_str(), p.tier.as_str(), p.abi_version), ("active", "native", 2));
    assert_eq!(reg.tools().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["sample.status", "sample.spawn", "sample.panic"]);
    assert_eq!(reg.importers()[0].extension, "sample");
    assert_eq!(reg.systems().len(), 1);

    // Ticked: the registered system ran and read the scene through the host API.
    let mut scene = UnifiedScene::new("it");
    scene.spawn("a");
    scene.spawn("b");
    for _ in 0..3 {
        reg.tick(1.0 / 60.0, &mut scene);
    }
    let status = reg.call_tool("sample.status", "{}", None).unwrap();
    assert_eq!(status, r#"{"build":"v1","ticks":3,"entities":2}"#);
    assert!(info(&reg).status_text.contains("v1:ticks=3"), "{}", info(&reg).status_text);

    // Tool with scene write access (granted).
    let out = reg.call_tool("sample.spawn", "{}", Some(&mut scene)).unwrap();
    assert!(out.starts_with("{\"spawned\":"), "{out}");
    assert_eq!(scene.entities.len(), 3);

    // Capability enforcement: revoke world.write, the same call is now refused and counted.
    reg.set_grants("aether.sample.native", Some(vec!["systems.register".into(), "tools.register".into(), "world.read".into()])).unwrap();
    let err = reg.call_tool("sample.spawn", "{}", Some(&mut scene)).unwrap_err();
    assert!(err.contains("\"denied\":true"), "{err}");
    assert_eq!(scene.entities.len(), 3, "refused call must have no effect");
    assert!(info(&reg).denied_calls >= 1);
    reg.set_grants("aether.sample.native", None).unwrap();
    assert!(reg.call_tool("sample.spawn", "{}", Some(&mut scene)).is_ok());

    // Outside a tick/tool window there is no scene to touch.
    // (The status tool reads cached values only, so it keeps working.)
    assert!(reg.call_tool("sample.status", "{}", None).is_ok());

    // A panic inside plugin code is contained by the SDK and reported as a tool error.
    assert!(reg.call_tool("sample.panic", "{}", None).is_err());
    assert_eq!(info(&reg).state, "active");

    // Importer through the host.
    assert_eq!(reg.import_asset("level.sample", b"abc", None).unwrap(), b"ABC");

    // Hot reload: overwrite the installed library with the v2 build, poll, state carries over.
    reg.tick(1.0 / 60.0, &mut scene);
    reg.tick(1.0 / 60.0, &mut scene);
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::copy(&b.v2, &lib).unwrap();
    let reloads = reg.poll_hot_reloads();
    assert_eq!(reloads.len(), 1, "{reloads:?}");
    let rep = reloads[0].as_ref().expect("hot reload succeeds");
    assert_eq!((rep.old_build.as_str(), rep.new_build.as_str()), ("v1", "v2"));
    assert!(rep.state_restored && rep.state_bytes == Some(8));
    assert!(rep.micros > 0);
    let status = reg.call_tool("sample.status", "{}", None).unwrap();
    assert!(status.starts_with(r#"{"build":"v2","ticks":5,"#), "state must survive the reload: {status}");
    reg.tick(1.0 / 60.0, &mut scene);
    assert!(reg.call_tool("sample.status", "{}", None).unwrap().contains("\"ticks\":6"));
    assert_eq!(info(&reg).reload_count, 1);

    // Measured reload time over repeated swaps (alternating builds), printed for the report.
    let mut micros = Vec::new();
    for n in 0..20 {
        std::fs::copy(if n % 2 == 0 { &b.v1 } else { &b.v2 }, &lib).unwrap();
        let r = reg.reload("aether.sample.native", None).expect("reload");
        assert!(r.state_restored);
        micros.push(r.micros);
    }
    micros.sort_unstable();
    println!(
        "PLUGIN_RELOAD_MICROS min={} median={} max={} (native sample, {} reloads, opt-level=1 cdylib)",
        micros[0], micros[micros.len() / 2], micros[micros.len() - 1], micros.len()
    );

    // Unload: registrations vanish and the shadow copies are cleaned up.
    assert!(reg.unload("aether.sample.native"));
    assert!(reg.tools().is_empty() && reg.importers().is_empty() && reg.systems().is_empty());
    assert!(reg.call_tool("sample.status", "{}", None).is_err());
    drop(reg);
    let _ = std::fs::remove_dir_all(&project);
}

#[test]
fn signing_policy_trust_store_tamper_and_reload_verification() {
    let b = built();
    let seed = [42u8; 32];
    let key = hex_encode(&ed25519_public_key(&seed));
    let project = temp_project("signed");
    let lib = install(&project, &b.v1, &ALL_CAPS);
    let plugin_dir = project.join("plugins/aether.sample.native");

    // Unsigned + default policy: blocked with a clear instruction.
    let mut reg = PluginRegistry::new(PluginTarget::Editor);
    reg.discover_dir(&project.join("plugins"));
    let report = reg.activate();
    assert!(report.problems[0].1.contains("allow_unsigned"), "{:?}", report.problems);
    assert_eq!(info(&reg).state, "blocked");
    drop(reg);

    // Signed by a trusted key: loads without allow_unsigned.
    sign_package(&plugin_dir, &seed).unwrap();
    let make = |trusted: Vec<String>| {
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        let mut s = ProjectPluginSettings::default();
        s.trusted_keys = trusted;
        reg.set_settings(s);
        reg.discover_dir(&project.join("plugins"));
        reg
    };
    let mut reg = make(vec![key.clone()]);
    let report = reg.activate();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert!(info(&reg).signature.starts_with("signed:"));
    let mut scene = UnifiedScene::new("it");
    reg.tick(0.016, &mut scene);

    // Replacing the binary without re-signing: the reload is refused and the old build keeps running.
    std::fs::copy(&b.v2, &lib).unwrap();
    let err = reg.reload("aether.sample.native", None).unwrap_err();
    assert!(err.contains("modified after signing"), "{err}");
    assert_eq!(info(&reg).state, "active");
    assert!(reg.call_tool("sample.status", "{}", None).unwrap().contains("\"build\":\"v1\""));
    // Re-signing the new build makes the reload legal, and the state carries over.
    sign_package(&plugin_dir, &seed).unwrap();
    let rep = reg.reload("aether.sample.native", None).unwrap();
    assert!(rep.state_restored);
    assert!(reg.call_tool("sample.status", "{}", None).unwrap().contains("\"build\":\"v2\""));
    drop(reg);

    // A fresh session refuses a tampered binary and an untrusted signer, even with allow_unsigned.
    std::fs::copy(&b.v1, &lib).unwrap();
    let mut reg = make(vec![key.clone()]);
    let report = reg.activate();
    assert!(report.problems[0].1.contains("modified after signing"), "{:?}", report.problems);
    drop(reg);
    sign_package(&plugin_dir, &seed).unwrap();
    let mut reg = make(vec![hex_encode(&ed25519_public_key(&[1u8; 32]))]);
    reg.set_settings({
        let mut s = ProjectPluginSettings::default();
        s.allow_unsigned = true;
        s.trusted_keys = vec![hex_encode(&ed25519_public_key(&[1u8; 32]))];
        s
    });
    let report = reg.activate();
    assert!(report.problems[0].1.contains("trust store"), "{:?}", report.problems);
    drop(reg);
    let _ = std::fs::remove_dir_all(&project);
}

#[test]
fn legacy_v1_library_still_loads_with_wired_host_callbacks() {
    let b = built();
    let src = repo_root().join("examples/plugins/hello_aether_plugin.rs");
    let out = b.dir.join("legacy").join(lib_name("hello_aether_plugin"));
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    rustc(&["--crate-type", "cdylib", "--edition", "2021", src.to_str().unwrap(), "-o", out.to_str().unwrap()], &[]);

    let mut reg = PluginRegistry::new(PluginTarget::Editor);
    // Unsigned loose library: refused until the project allows unsigned plugins.
    assert_eq!(reg.add_loose_library(&out).unwrap(), "aether.hello_plugin");
    assert!(reg.activate().problems[0].1.contains("allow_unsigned"));
    let mut s = ProjectPluginSettings::default();
    s.allow_unsigned = true;
    reg.set_settings(s);
    let report = reg.activate();
    assert!(report.problems.is_empty(), "{:?}", report.problems);

    let mut scene = UnifiedScene::new("legacy");
    reg.tick(0.016, &mut scene);
    reg.tick(0.016, &mut scene);
    let p = reg.list().remove(0);
    assert_eq!((p.abi_version, p.state.as_str()), (1, "active"));
    assert!(p.status_text.contains("ticks=2"), "{}", p.status_text);
    // v1 `log_utf8` is wired to the host log now (it used to be a None callback).
    assert!(reg.logs().iter().any(|l| l.plugin == "aether.hello_plugin" && l.message.contains("loaded")), "{:?}", reg.logs());
}

#[test]
fn incompatible_abi_is_rejected_with_a_clear_error() {
    let b = built();
    let dir = b.dir.join("badabi");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("bad.rs");
    std::fs::write(
        &src,
        r#"
#[repr(C)] pub struct T { size: u32, abi: u32 }
static TABLE: T = T { size: 88, abi: 99 };
unsafe impl Sync for T {}
#[no_mangle] pub extern "C" fn aether_plugin_entry(_h: *const u8) -> *const T { &TABLE }
"#,
    )
    .unwrap();
    let out = dir.join(lib_name("bad_abi"));
    rustc(&["--crate-type", "cdylib", "--edition", "2021", src.to_str().unwrap(), "-o", out.to_str().unwrap()], &[]);
    let mut reg = PluginRegistry::new(PluginTarget::Editor);
    let err = reg.add_loose_library(&out).unwrap_err();
    assert!(err.contains("ABI mismatch") && err.contains("v99"), "{err}");
    // A library with neither entry nor v1 symbols names what is missing.
    let src2 = dir.join("none.rs");
    std::fs::write(&src2, "#[no_mangle] pub extern \"C\" fn unrelated() {}\n").unwrap();
    let out2 = dir.join(lib_name("none"));
    rustc(&["--crate-type", "cdylib", "--edition", "2021", src2.to_str().unwrap(), "-o", out2.to_str().unwrap()], &[]);
    let err = reg.add_loose_library(&out2).unwrap_err();
    assert!(err.contains("aether_plugin_entry"), "{err}");
}

#[test]
fn reload_time_is_measured_with_wall_clock_outside_the_registry_too() {
    // Cross-check: the registry's own `micros` is not larger than an external stopwatch.
    let b = built();
    let project = temp_project("timing");
    let lib = install(&project, &b.v1, &ALL_CAPS);
    let mut reg = dev_registry(&project);
    reg.discover_dir(&project.join("plugins"));
    assert!(reg.activate().problems.is_empty());
    std::fs::copy(&b.v2, &lib).unwrap();
    let t0 = Instant::now();
    let r = reg.reload("aether.sample.native", None).unwrap();
    let outer = t0.elapsed().as_micros() as u64;
    assert!(r.micros <= outer, "{} > {}", r.micros, outer);
    drop(reg);
    let _ = std::fs::remove_dir_all(&project);
}

