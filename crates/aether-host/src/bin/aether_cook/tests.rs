//! Tests for `aether-cook` (module of the binary crate).
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base
            .join("aether_cook_unit_tests")
            .join(format!("{label}_{}_{}", std::process::id(), seq));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_test_obj(path: &Path) {
    fs::write(
        path,
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n",
    )
    .unwrap();
}

#[test]
fn provenance_cook_handles_mixed_and_sidecarless_assets_and_rejects_bad_meta() {
    let td = TestDir::new("prov_cook");
    let in_dir = td.0.join("in");
    let out_dir = td.0.join("out");
    fs::create_dir_all(&in_dir).unwrap();

    let obj_p = in_dir.join("hero.obj");
    write_test_obj(&obj_p);
    let id = AssetId::new_v4();
    fs::write(
        AssetRegistry::sidecar_path(&obj_p),
        format!(
            r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_assisted","ai_generated":true,"provider":"forge3d_local","human_authored_ratio":0.6,"disclose_steam":true}}}}"#
        ),
    )
    .unwrap();
    // Sidecar-less auxiliary audio & story files
    let wav = aether_core::encode_wav(&aether_core::synth_sfx(aether_core::SfxPreset::Chime, 48_000), 48_000);
    fs::write(in_dir.join("sfx.wav"), wav).unwrap();
    fs::write(in_dir.join("story.ink.json"), r#"{"inkVersion":21,"root":[]}"#).unwrap();

    let cfg = CookCliConfig {
        input: in_dir.clone(),
        output: out_dir.clone(),
        target: "windows".to_string(),
        texture_dim: 64,
        lods: vec![1.0, 0.5],
        validate_orm: false,
        provenance: true,
        strict: true,
        pack_atlas: None,
        ..CookCliConfig::new(PathBuf::new(), PathBuf::new())
    };
    let summary = run_cook(&cfg).expect("provenance cook succeeds");
    assert_eq!(summary["ok"], true);
    let manifest_path = out_dir.join("provenance_manifest.json");
    assert!(manifest_path.is_file());
    let doc: Value = serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(doc["steam_disclosure"]["uses_generative_ai"], true);
    assert_eq!(doc["steam_disclosure"]["contains_ai_generated"], true);
    assert_eq!(doc["steam_disclosure"]["disclosure_required"], true);
    assert!(doc["assets"].as_array().unwrap().len() >= 3);

    // Corrupt JSON meta must fail
    fs::write(in_dir.join("bad.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    fs::write(in_dir.join("bad.obj.aether.meta"), "{corrupt").unwrap();
    assert!(run_cook(&cfg).is_err());

    // Unknown origin must fail
    fs::remove_file(in_dir.join("bad.obj.aether.meta")).unwrap();
    let bad_id = AssetId::new_v4();
    fs::write(
        in_dir.join("bad.obj.aether.meta"),
        format!(
            r#"{{"schema_version":1,"asset_id":"{bad_id}","kind":"mesh","source_hash":"deadbeef1234","ai_provenance":{{"origin":"alien_unknown_origin_999"}}}}"#
        ),
    )
    .unwrap();
    assert!(run_cook(&cfg).is_err());
}

#[test]
fn provenance_cook_allows_meta_only_dir_and_rejects_empty_dir() {
    let td = TestDir::new("prov_meta_only");
    let empty_dir = td.0.join("empty");
    let meta_only_dir = td.0.join("meta_only");
    let out_dir = td.0.join("out");
    fs::create_dir_all(&empty_dir).unwrap();
    fs::create_dir_all(&meta_only_dir).unwrap();

    let empty_cfg = CookCliConfig {
        input: empty_dir,
        output: out_dir.clone(),
        target: "windows".to_string(),
        texture_dim: 64,
        lods: vec![1.0],
        validate_orm: false,
        provenance: true,
        strict: true,
        pack_atlas: None,
        ..CookCliConfig::new(PathBuf::new(), PathBuf::new())
    };
    assert!(run_cook(&empty_cfg).is_err());

    let id = AssetId::new_v4();
    fs::write(
        meta_only_dir.join("stone_albedo.png.aether.meta"),
        format!(
            r#"{{"schema_version":1,"asset_id":"{id}","kind":"texture","source_hash":"deadbeef1234","ai_provenance":{{"origin":"ai_assisted","ai_generated":true,"provider":"comfyui_local","human_authored_ratio":0.7,"disclose_steam":true}}}}"#
        ),
    )
    .unwrap();
    let meta_cfg = CookCliConfig {
        input: meta_only_dir,
        output: out_dir.clone(),
        ..empty_cfg
    };
    let summary = run_cook(&meta_cfg).expect("meta-only provenance cook succeeds");
    assert_eq!(summary["ok"], true);
    assert!(out_dir.join("provenance_manifest.json").is_file());
}

#[test]
fn pad_to_multiple_of_4_rejects_overflow_and_occlusion_cooks_linear_t5() {
    assert!(pad_to_multiple_of_4_rgba8(0x8000_0000, 0x8000_0000, &[0u8; 16]).is_err());
    assert!(pad_to_multiple_of_4_rgba8(4, 4, &[0u8; 12]).is_err());

    // Verify ao_only.glb occlusionTexture is cooked with srgb == false
    let td = TestDir::new("ao_only_cook");
    let in_dir = td.0.join("in");
    let out_dir = td.0.join("out");
    fs::create_dir_all(&in_dir).unwrap();

    // 2x2 PNG bytes
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[180u8; 16]).unwrap();
    }
    // Minimal GLB with POSITION + TEXCOORD_0 + occlusionTexture
    let mut bin = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    for f in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let img_offset = bin.len();
    bin.extend_from_slice(&png_bytes);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let doc = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "material": 0 }] }],
        "materials": [{ "occlusionTexture": { "index": 0 } }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 2, "mimeType": "image/png" }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
            { "buffer": 0, "byteOffset": img_offset, "byteLength": png_bytes.len() }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }
        ]
    });
    let mut json_chunk = serde_json::to_vec(&doc).unwrap();
    while !json_chunk.len().is_multiple_of(4) {
        json_chunk.push(b' ');
    }
    let total_len = 12 + 8 + json_chunk.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_chunk);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    fs::write(in_dir.join("ao_only.glb"), &glb).unwrap();

    let cfg = CookCliConfig {
        input: in_dir,
        output: out_dir.clone(),
        target: "windows".to_string(),
        texture_dim: 64,
        lods: vec![1.0],
        validate_orm: false,
        provenance: false,
        strict: true,
        pack_atlas: None,
        ..CookCliConfig::new(PathBuf::new(), PathBuf::new())
    };
    let summary = run_cook(&cfg).expect("ao_only.glb cook succeeds");
    assert_eq!(summary["ok"], true);
    let cook_manifest: Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("cook_manifest.json")).unwrap())
            .unwrap();
    let tex0 = &cook_manifest["textures"].as_array().unwrap()[0];
    assert_eq!(tex0["srgb"], false, "occlusionTexture must be cooked linear: {tex0}");
}

#[test]
fn standalone_texture_stem_tokenization_preserves_srgb_for_storm_albedo_and_linear_for_hero_orm() {
    let td = TestDir::new("stem_tok");
    let in_dir = td.0.join("in");
    let out_dir = td.0.join("out");
    fs::create_dir_all(&in_dir).unwrap();

    let write_png = |path: &Path| {
        let mut png_bytes = Vec::new();
        let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[160u8; 64]).unwrap();
        drop(w);
        fs::write(path, png_bytes).unwrap();
    };

    write_png(&in_dir.join("storm_albedo_01.png"));
    write_png(&in_dir.join("normalmap_albedo.png"));
    write_png(&in_dir.join("rough_stone_albedo.png"));
    write_png(&in_dir.join("hero_orm_01.png"));
    write_png(&in_dir.join("hero_normal_01.png"));

    let cfg = CookCliConfig {
        input: in_dir,
        output: out_dir.clone(),
        target: "windows".to_string(),
        texture_dim: 64,
        lods: vec![1.0],
        validate_orm: false,
        provenance: false,
        strict: true,
        pack_atlas: None,
        ..CookCliConfig::new(PathBuf::new(), PathBuf::new())
    };
    let summary = run_cook(&cfg).expect("stem tokenization cook succeeds");
    assert_eq!(summary["ok"], true);

    let cook_manifest: Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("cook_manifest.json")).unwrap())
            .unwrap();
    let textures = cook_manifest["textures"].as_array().unwrap();
    let srgb_for = |needle: &str| -> bool {
        textures
            .iter()
            .find(|t| {
                t["source"]
                    .as_str()
                    .is_some_and(|s| s.ends_with(needle))
            })
            .and_then(|t| t["srgb"].as_bool())
            .unwrap_or_else(|| panic!("missing texture {needle} in {textures:?}"))
    };

    assert!(srgb_for("storm_albedo_01.png"), "storm_albedo_01 must cook srgb");
    assert!(srgb_for("normalmap_albedo.png"), "normalmap_albedo must cook srgb");
    assert!(srgb_for("rough_stone_albedo.png"), "rough_stone_albedo must cook srgb");
    assert!(!srgb_for("hero_orm_01.png"), "hero_orm_01 must cook linear");
    assert!(!srgb_for("hero_normal_01.png"), "hero_normal_01 must cook linear");
}

// ---- incremental cook, DDC, targets, server strip, encryption, patches, packaging ----

fn tiny_png(path: &Path, w: u32, h: u32, fill: u8) {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    let data: Vec<u8> = (0..w * h * 4).map(|i| fill.wrapping_add((i % 251) as u8)).collect();
    wr.write_image_data(&data).unwrap();
    drop(wr);
    fs::write(path, bytes).unwrap();
}

fn quiet_cfg(input: &Path, output: &Path) -> CookCliConfig {
    CookCliConfig {
        texture_dim: 64,
        lods: vec![1.0],
        strict: true,
        ..CookCliConfig::new(input.to_path_buf(), output.to_path_buf())
    }
}

#[test]
fn unknown_target_is_an_error_and_astc_targets_cook_astc() {
    let err = resolve_target("dreamcast").unwrap_err();
    assert!(err.contains("unknown --target"), "{err}");
    let quest = resolve_target("quest3").unwrap();
    assert!(quest.astc, "Quest 3 cooks ASTC now");
    assert!(!resolve_target("windows").unwrap().astc);
    assert!(resolve_target("server").unwrap().server);
    assert_eq!(resolve_target("steam_deck").unwrap().max_texture_dim, 2048);
    assert_eq!(resolve_target("switch").unwrap().max_texture_dim, 1024);
    assert_eq!(resolve_target("windows").unwrap().max_texture_dim, 4096);
}

#[test]
fn target_flag_changes_the_cooked_output() {
    let td = TestDir::new("target_effect");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    tiny_png(&in_dir.join("wide_albedo.png"), 1032, 8, 7);
    let dims = |target: &str| {
        let mut cfg = quiet_cfg(&in_dir, &td.0.join(format!("out_{target}")));
        cfg.target = target.to_string();
        run_cook(&cfg).unwrap();
        let m: Value = serde_json::from_slice(&fs::read(cfg.output.join("cook_manifest.json")).unwrap()).unwrap();
        assert_eq!(m["target"], target);
        m["textures"][0]["width"].as_u64().unwrap()
    };
    assert_eq!(dims("windows"), 1032, "windows keeps the source size");
    assert_eq!(dims("switch"), 516, "switch caps textures at 1024 so the edge is halved");
    let mut bad = quiet_cfg(&in_dir, &td.0.join("out_bad"));
    bad.target = "dreamcast".to_string();
    assert!(run_cook(&bad).is_err());
}

#[test]
fn second_cook_is_skipped_and_an_edit_recooks_only_that_asset() {
    let td = TestDir::new("incremental");
    let in_dir = td.0.join("in");
    let out = td.0.join("out");
    fs::create_dir_all(&in_dir).unwrap();
    for (i, n) in ["a_albedo", "b_albedo", "c_albedo"].iter().enumerate() {
        tiny_png(&in_dir.join(format!("{n}.png")), 16, 16, i as u8 * 40);
    }
    let cfg = quiet_cfg(&in_dir, &out);

    let cold = run_cook(&cfg).unwrap();
    assert_eq!(cold["warm_skip"], false);
    assert_eq!(cold["cache"]["assets_cooked"], 3);
    assert_eq!(cold["cache"]["assets_from_cache"], 0);

    let warm = run_cook(&cfg).unwrap();
    assert_eq!(warm["warm_skip"], true, "nothing changed: the pak must not be rebuilt");
    assert_eq!(warm["apak_id"], cold["apak_id"]);

    // Same size, different bytes: must be noticed even though the stat index is fresh.
    tiny_png(&in_dir.join("b_albedo.png"), 16, 16, 200);
    let edited = run_cook(&cfg).unwrap();
    assert_eq!(edited["warm_skip"], false);
    assert_eq!(edited["cache"]["assets_cooked"], 1, "only the edited asset is cooked");
    assert_eq!(edited["cache"]["assets_from_cache"], 2);
    assert_ne!(edited["apak_id"], cold["apak_id"]);

    // A different texture size setting is a different key: everything recooks.
    let mut other = cfg.clone();
    other.lods = vec![1.0, 0.5];
    other.texture_dim = 32;
    assert_eq!(run_cook(&other).unwrap()["cache"]["assets_cooked"], 3);

    // --force rebuilds the pak but still serves assets from the cache.
    let mut forced = cfg.clone();
    forced.force = true;
    let f = run_cook(&forced).unwrap();
    assert_eq!(f["warm_skip"], false);
    assert_eq!(f["cache"]["assets_cooked"], 0);
    assert_eq!(f["cache"]["assets_from_cache"], 3);
}

#[test]
fn cache_survives_deleting_the_output_and_pak_bytes_are_reproducible() {
    let td = TestDir::new("ddc_repro");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    for i in 0..4u8 {
        tiny_png(&in_dir.join(format!("t{i}_albedo.png")), 24, 12, i * 30);
    }
    let cfg = quiet_cfg(&in_dir, &td.0.join("out1"));
    let first = run_cook(&cfg).unwrap();
    let bytes1 = fs::read(cfg.output.join("cooked.apak")).unwrap();

    fs::remove_dir_all(&cfg.output).unwrap();
    let second = run_cook(&cfg).unwrap();
    assert_eq!(second["cache"]["assets_from_cache"], 4, "{second}");
    assert_eq!(second["cache"]["assets_cooked"], 0);
    assert_eq!(fs::read(cfg.output.join("cooked.apak")).unwrap(), bytes1, "cache-served pak is byte-identical");

    // Cold cook with no cache at all, parallel across threads: identical bytes again.
    let mut nocache = quiet_cfg(&in_dir, &td.0.join("out3"));
    nocache.no_cache = true;
    run_cook(&nocache).unwrap();
    assert_eq!(fs::read(nocache.output.join("cooked.apak")).unwrap(), bytes1, "parallel cook is deterministic");
    assert_eq!(first["apak_id"], second["apak_id"]);
}

#[test]
fn server_target_strips_textures_and_audio_and_keeps_scene_and_collision() {
    let td = TestDir::new("server_cook");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    write_test_obj(&in_dir.join("floor.obj"));
    tiny_png(&in_dir.join("wall_albedo.png"), 16, 16, 3);
    let wav = aether_core::encode_wav(&aether_core::synth_sfx(aether_core::SfxPreset::Chime, 48_000), 48_000);
    fs::write(in_dir.join("sfx.wav"), wav).unwrap();
    let scene = td.0.join("scene.aether");
    fs::write(&scene, "scene placeholder").unwrap();

    let mut full = quiet_cfg(&in_dir, &td.0.join("full"));
    full.scene = Some(scene.clone());
    run_cook(&full).unwrap();
    let mut srv = quiet_cfg(&in_dir, &td.0.join("srv"));
    srv.target = "server".to_string();
    srv.scene = Some(scene);
    let s = run_cook(&srv).unwrap();
    assert_eq!(s["textures_cooked"], 0);
    assert_eq!(s["audio_cooked"], 0);

    let pak = Pak::open(&srv.output.join("cooked.apak"), None).unwrap();
    let names: Vec<&str> = pak.names().collect();
    assert!(names.contains(&"scene.aether"), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("collision/")), "{names:?}");
    for n in &names {
        assert!(
            !n.starts_with("textures/") && !n.starts_with("audio/") && !n.starts_with("meshes/") && !n.contains("shader"),
            "server pak must not carry render/audio data: {n}"
        );
    }
    let full_pak = Pak::open(&full.output.join("cooked.apak"), None).unwrap();
    assert!(full_pak.names().any(|n| n.starts_with("textures/")));
    assert!(full_pak.names().any(|n| n.starts_with("audio/")));
    let full_len = fs::metadata(full.output.join("cooked.apak")).unwrap().len();
    let srv_len = fs::metadata(srv.output.join("cooked.apak")).unwrap().len();
    assert!(srv_len < full_len, "server pak {srv_len} must be smaller than full pak {full_len}");
}

#[test]
fn encrypted_cook_roundtrips_and_does_not_leak_names() {
    let td = TestDir::new("enc_cook");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    tiny_png(&in_dir.join("secret_hero_albedo.png"), 16, 16, 9);
    let mut cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    cfg.key = Some([0x42; 32]);
    let s = run_cook(&cfg).unwrap();
    assert_eq!(s["apak_encrypted"], true);
    let raw = fs::read(cfg.output.join("cooked.apak")).unwrap();
    assert!(!raw.windows(11).any(|w| w == b"secret_hero"), "entry names must not appear in the file");
    assert!(Pak::open(&cfg.output.join("cooked.apak"), None).is_err());
    assert!(Pak::open(&cfg.output.join("cooked.apak"), Some(&[1; 32])).is_err());
    let pak = Pak::open(&cfg.output.join("cooked.apak"), Some(&[0x42; 32])).unwrap();
    pak.verify_all().unwrap();
    assert!(pak.names().any(|n| n == "textures/secret_hero_albedo.bc7"));
}

#[test]
fn patch_over_base_pak_carries_only_the_changed_asset() {
    let td = TestDir::new("patch_cook");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    for i in 0..3u8 {
        tiny_png(&in_dir.join(format!("p{i}_albedo.png")), 16, 16, i * 50);
    }
    let v1 = quiet_cfg(&in_dir, &td.0.join("v1"));
    run_cook(&v1).unwrap();
    tiny_png(&in_dir.join("p1_albedo.png"), 16, 16, 222);
    fs::remove_file(in_dir.join("p2_albedo.png")).unwrap();
    let v2 = quiet_cfg(&in_dir, &td.0.join("v2"));
    run_cook(&v2).unwrap();

    let patch_path = td.0.join("v1_to_v2.apak");
    let args: Vec<String> = [
        "--base", &v1.output.join("cooked.apak").to_string_lossy(),
        "--new", &v2.output.join("cooked.apak").to_string_lossy(),
        "--output", &patch_path.to_string_lossy(),
    ].iter().map(|s| s.to_string()).collect();
    let r = run_patch(&args).unwrap();
    assert!(r["unchanged_skipped"].as_u64().unwrap() >= 1, "{r}");

    let base = Pak::open(&v1.output.join("cooked.apak"), None).unwrap();
    let mut stack = PakStack::new(base).unwrap();
    stack.mount(Pak::open(&patch_path, None).unwrap()).unwrap();
    let want = Pak::open(&v2.output.join("cooked.apak"), None).unwrap();
    let mut want_names: Vec<String> = want.names().map(str::to_string).collect();
    want_names.sort();
    assert_eq!(stack.names(), want_names, "patched view lists exactly the v2 entries");
    for n in &want_names {
        assert_eq!(stack.get(n).unwrap().unwrap().as_ref(), want.get(n).unwrap().unwrap().as_ref(), "{n}");
    }
    let verify_args: Vec<String> = vec![
        v1.output.join("cooked.apak").to_string_lossy().into_owned(),
        "--patch".to_string(),
        patch_path.to_string_lossy().into_owned(),
    ];
    assert_eq!(run_verify(&verify_args).unwrap()["layers"], 2);
}

#[test]
fn banded_block_compression_matches_a_single_call() {
    let (w, h) = (8u32, 300u32);
    let rgba: Vec<u8> = (0..w * h * 4).map(|i| ((i * 31 + i / 7) % 256) as u8).collect();
    for fmt in [
        TexFormat::Bc1,
        TexFormat::Bc5,
        TexFormat::Bc7,
        TexFormat::Astc { bx: 6, by: 6 },
        TexFormat::Astc { bx: 8, by: 8 },
        TexFormat::AstcNormal { bx: 4, by: 4 },
    ] {
        let single = tex_codec::encode_level(fmt, TexQuality::Normal, w, h, &rgba);
        assert_eq!(compress_level(fmt, TexQuality::Normal, w, h, &rgba), single, "{fmt:?}");
    }
}

#[test]
fn cooked_asset_blob_roundtrips_and_rejects_truncation() {
    let a = CookedAsset {
        entries: vec![
            CookedEntry { prefix: "textures".into(), stem: "x".into(), ext: "bc7".into(), data: vec![1, 2, 3] },
            CookedEntry { prefix: String::new(), stem: "scene".into(), ext: "aether".into(), data: vec![] },
        ],
        meta: json!({"k": [1, 2]}),
    };
    let enc = a.encode();
    assert_eq!(CookedAsset::decode(&enc).unwrap(), a);
    assert!(CookedAsset::decode(&enc[..enc.len() - 3]).is_err());
    assert!(CookedAsset::decode(b"nope").is_err());
}

#[test]
fn referenced_files_finds_obj_materials_and_gltf_buffers() {
    let td = TestDir::new("refs");
    fs::write(td.0.join("m.mtl"), "newmtl a\nmap_Kd skin.png\n").unwrap();
    fs::write(td.0.join("skin.png"), b"x").unwrap();
    fs::write(td.0.join("m.obj"), "mtllib m.mtl\nv 0 0 0\n").unwrap();
    let refs = referenced_files(&td.0.join("m.obj"));
    let names: Vec<String> = refs.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert!(names.contains(&"m.mtl".to_string()) && names.contains(&"skin.png".to_string()), "{names:?}");
    fs::write(td.0.join("data.bin"), b"y").unwrap();
    fs::write(
        td.0.join("g.gltf"),
        r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"data.bin","byteLength":1},{"uri":"data:application/octet-stream;base64,AA==","byteLength":1}]}"#,
    )
    .unwrap();
    let refs = referenced_files(&td.0.join("g.gltf"));
    assert_eq!(refs.len(), 1);
}

#[test]
fn changing_a_referenced_material_changes_the_asset_key() {
    let td = TestDir::new("dep_key");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    fs::write(in_dir.join("m.mtl"), "newmtl a\nKd 1 0 0\n").unwrap();
    fs::write(in_dir.join("m.obj"), "mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl a\nf 1 2 3\n").unwrap();
    let cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    let first = run_cook(&cfg).unwrap();
    assert_eq!(first["cache"]["assets_cooked"], 1);
    fs::write(in_dir.join("m.mtl"), "newmtl a\nKd 0 1 0\n").unwrap();
    let second = run_cook(&cfg).unwrap();
    assert_eq!(second["warm_skip"], false, "a referenced file changed");
    assert_eq!(second["cache"]["assets_cooked"], 1, "so the mesh must be recooked, not served stale");
}

#[test]
fn stat_index_does_not_trust_recently_modified_files() {
    let mut idx = StatIndex::default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    idx.written_ns = now;
    let sha = to_hex(&[7u8; 32]);
    idx.entries.insert("old".into(), (10, now - 60_000_000_000, sha.clone()));
    idx.entries.insert("fresh".into(), (10, now - 500_000_000, sha));
    assert!(idx.trusted("old", 10, now - 60_000_000_000).is_some());
    assert!(idx.trusted("old", 11, now - 60_000_000_000).is_none(), "size change");
    assert!(idx.trusted("old", 10, now - 59_000_000_000).is_none(), "mtime change");
    assert!(idx.trusted("fresh", 10, now - 500_000_000).is_none(), "modified within the racy window");
}

fn fake_exe(dir: &Path, name: &str, magic: &[u8]) {
    fs::create_dir_all(dir).unwrap();
    let mut b = magic.to_vec();
    b.extend_from_slice(&[0u8; 256]);
    fs::write(dir.join(name), b).unwrap();
}

/// Minimal zip reader: checks the central directory and inflates every entry against its CRC.
fn read_zip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    use flate2::read::DeflateDecoder;
    let u16_at = |o: usize| u16::from_le_bytes(bytes[o..o + 2].try_into().unwrap()) as usize;
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
    let eocd = bytes.len() - 22;
    assert_eq!(u32_at(eocd), 0x0605_4b50);
    let (count, mut c) = (u16_at(eocd + 10), u32_at(eocd + 16));
    let mut out = BTreeMap::new();
    for _ in 0..count {
        assert_eq!(u32_at(c), 0x0201_4b50);
        let (method, crc, csize, usize_, nlen, elen, clen, off) =
            (u16_at(c + 10), u32_at(c + 16), u32_at(c + 20), u32_at(c + 24), u16_at(c + 28), u16_at(c + 30), u16_at(c + 32), u32_at(c + 42));
        let name = String::from_utf8(bytes[c + 46..c + 46 + nlen].to_vec()).unwrap();
        let data_off = off + 30 + u16_at(off + 26) + u16_at(off + 28);
        let body = &bytes[data_off..data_off + csize];
        let raw = if method == 8 {
            let mut v = Vec::new();
            DeflateDecoder::new(body).read_to_end(&mut v).unwrap();
            v
        } else {
            body.to_vec()
        };
        assert_eq!(raw.len(), usize_);
        let mut h = flate2::Crc::new();
        h.update(&raw);
        assert_eq!(h.sum() as usize, crc, "crc of {name}");
        out.insert(name, raw);
        c += 46 + nlen + elen + clen;
    }
    out
}

#[test]
fn package_refuses_a_binary_of_the_wrong_format_for_the_target() {
    let td = TestDir::new("pkg_wrong_fmt");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    tiny_png(&in_dir.join("a_albedo.png"), 8, 8, 1);
    fake_exe(&td.0.join("bin"), "aether-player", b"\x7fELF");
    let mut cfg = quiet_cfg(&in_dir, &td.0.join("pkg"));
    cfg.target = "windows".to_string();
    let popts = PackageOpts { bin_dir: Some(td.0.join("bin")), ..Default::default() };
    let err = package::run_package(&cfg, &popts).unwrap_err();
    assert!(err.contains("needs a pe executable"), "{err}");
    cfg.target = "ps5".to_string();
    assert!(package::run_package(&cfg, &popts).unwrap_err().contains("not implemented"));
}

#[test]
fn package_builds_a_runnable_folder_zip_and_separate_symbols() {
    let td = TestDir::new("pkg_ok");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    tiny_png(&in_dir.join("a_albedo.png"), 8, 8, 1);
    write_test_obj(&in_dir.join("floor.obj"));
    let bin = td.0.join("bin");
    fake_exe(&bin, "aether-player.exe", b"MZ");
    fs::write(bin.join("aether_player.pdb"), b"pdb bytes").unwrap();
    let mut cfg = quiet_cfg(&in_dir, &td.0.join("pkg"));
    cfg.config = BuildConfig::Shipping;
    let popts = PackageOpts { name: Some("My Game!".into()), bin_dir: Some(bin), zip: true, encrypt: true, ..Default::default() };
    let r = package::run_package(&cfg, &popts).unwrap();
    assert_eq!(r["encrypted"], true);

    let game = td.0.join("pkg").join("MyGame");
    for f in ["MyGame.exe", "MyGame.apak", "MyGame.key", "launch.bat", "game_manifest.json"] {
        assert!(game.join(f).is_file(), "missing {f}");
    }
    assert!(!game.join("aether_player.pdb").exists(), "symbols must not ship inside the game folder");
    assert!(td.0.join("pkg").join("MyGame-symbols").join("aether_player.pdb").is_file());
    let manifest: Value = serde_json::from_slice(&fs::read(game.join("game_manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["build_config"], "shipping");
    assert_eq!(manifest["symbols_folder"], "MyGame-symbols");
    for rec in manifest["files"].as_array().unwrap() {
        let bytes = fs::read(game.join(rec["path"].as_str().unwrap())).unwrap();
        assert_eq!(rec["sha256"], to_hex(&sha256(&bytes)), "{rec}");
    }
    // The packaged key opens the packaged pak.
    let key = parse_hex32(&fs::read_to_string(game.join("MyGame.key")).unwrap(), "key").unwrap();
    Pak::open(&game.join("MyGame.apak"), Some(&key)).unwrap().verify_all().unwrap();
    let bat = fs::read_to_string(game.join("launch.bat")).unwrap();
    assert!(bat.contains("--key-env AETHER_TITLE_KEY") && bat.contains("MyGame.apak"), "{bat}");

    let zip = read_zip(&fs::read(r["zip"].as_str().unwrap()).unwrap());
    assert_eq!(zip["MyGame/MyGame.apak"], fs::read(game.join("MyGame.apak")).unwrap());
    assert!(zip.contains_key("MyGame/game_manifest.json"));
    let sym_zip = read_zip(&fs::read(r["symbols_zip"].as_str().unwrap()).unwrap());
    assert_eq!(sym_zip["MyGame-symbols/aether_player.pdb"], b"pdb bytes");
}

#[test]
fn package_refuses_to_overwrite_a_foreign_folder() {
    let td = TestDir::new("pkg_foreign");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    tiny_png(&in_dir.join("a_albedo.png"), 8, 8, 1);
    fake_exe(&td.0.join("bin"), "aether-player.exe", b"MZ");
    let out = td.0.join("pkg");
    fs::create_dir_all(out.join("Game")).unwrap();
    fs::write(out.join("Game").join("precious.txt"), b"keep").unwrap();
    let cfg = quiet_cfg(&in_dir, &out);
    let popts = PackageOpts { name: Some("Game".into()), bin_dir: Some(td.0.join("bin")), ..Default::default() };
    assert!(package::run_package(&cfg, &popts).unwrap_err().contains("refusing"));
    assert!(out.join("Game").join("precious.txt").is_file());
}

// ---- texture formats (wp/tex) ----

fn gradient_png(path: &Path, w: u32, h: u32, normal: bool) {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            if normal {
                let (fx, fy) = (x as f32 / w as f32 * 6.0, y as f32 / h as f32 * 5.0);
                let (nx, ny) = (0.4 * fx.sin(), 0.4 * fy.cos());
                let nz = (1.0f32 - nx * nx - ny * ny).sqrt();
                data.extend_from_slice(&[((nx * 0.5 + 0.5) * 255.0) as u8, ((ny * 0.5 + 0.5) * 255.0) as u8, ((nz * 0.5 + 0.5) * 255.0) as u8, 255]);
            } else {
                data.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x ^ y) * 7 % 256) as u8, 255]);
            }
        }
    }
    wr.write_image_data(&data).unwrap();
    drop(wr);
    fs::write(path, bytes).unwrap();
}

fn pak_names(out: &Path) -> Vec<String> {
    let pak = Pak::open(&out.join("cooked.apak"), None).unwrap();
    let mut n: Vec<String> = pak.names().map(str::to_string).collect();
    n.sort();
    n
}

#[test]
fn normal_maps_cook_bc5_and_decode_with_z_rebuilt() {
    let td = TestDir::new("bc5");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    gradient_png(&in_dir.join("rock_normal.png"), 64, 48, true);
    gradient_png(&in_dir.join("rock_albedo.png"), 64, 48, false);
    let cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    run_cook(&cfg).unwrap();
    let names = pak_names(&cfg.output);
    assert!(names.contains(&"textures/rock_normal.bc5".to_string()), "{names:?}");
    assert!(names.contains(&"textures/rock_albedo.bc7".to_string()), "{names:?}");
    let pak = Pak::open(&cfg.output.join("cooked.apak"), None).unwrap();
    let blob = pak.get("textures/rock_normal.bc5").unwrap().unwrap();
    let (w, h, rgba) = tex_codec::decode_cooked_texture(TexFormat::Bc5, &blob, None).unwrap();
    assert_eq!((w, h), (64, 48));
    // Z rebuilt: every texel is a near-unit vector.
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for p in rgba.chunks_exact(4) {
        let v = [f32::from(p[0]) / 127.5 - 1.0, f32::from(p[1]) / 127.5 - 1.0, f32::from(p[2]) / 127.5 - 1.0];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((len - 1.0).abs() < 0.06, "normal length {len}");
        assert_eq!(p[3], 255);
    }
    let m: Value = serde_json::from_slice(&pak.get("cook_manifest.json").unwrap().unwrap()).unwrap();
    let tex = m["textures"].as_array().unwrap();
    assert!(tex.iter().any(|t| t["entry"] == "textures/rock_normal.bc5" && t["srgb"] == false && t["format"] == "bc5"));
}

#[test]
fn astc_targets_cook_astc_and_the_decoder_agrees_with_an_independent_one() {
    let td = TestDir::new("astc");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    gradient_png(&in_dir.join("wall_albedo.png"), 50, 38, false);
    gradient_png(&in_dir.join("wall_normal.png"), 50, 38, true);
    let mut cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    cfg.target = "quest3".to_string();
    cfg.texture_dim = 4096;
    run_cook(&cfg).unwrap();
    let names = pak_names(&cfg.output);
    assert!(names.contains(&"textures/wall_albedo.astc6x6".to_string()), "{names:?}");
    assert!(names.contains(&"textures/wall_normal.astc4x4n".to_string()), "{names:?}");
    let pak = Pak::open(&cfg.output.join("cooked.apak"), None).unwrap();
    let blob = pak.get("textures/wall_albedo.astc6x6").unwrap().unwrap();
    let levels = tex_codec::parse_mip_blob(&blob).unwrap();
    assert_eq!(levels.len(), 6, "50x38 has 6 levels");
    // Every block of every level decodes identically with our decoder and basisu's.
    for (w, h, data) in levels {
        let ours = tex_codec::decode_level(TexFormat::Astc { bx: 6, by: 6 }, w, h, data);
        let (nbx, nby) = (w.div_ceil(6), h.div_ceil(6));
        for j in 0..nby {
            for i in 0..nbx {
                let off = ((j * nbx + i) * 16) as usize;
                let mut raw = [0u8; 16];
                raw.copy_from_slice(&data[off..off + 16]);
                let log = basisu::astc::unpack::unpack_block(&raw, 6, 6).expect("valid ASTC block");
                let mut theirs = [[0u8; 4]; 36];
                basisu::astc::decode::decode_block_ldr8(&log, 6, 6, false, &mut theirs).expect("decodes");
                for y in 0..6 {
                    for x in 0..6 {
                        let (px, py) = (i * 6 + x, j * 6 + y);
                        if px < w && py < h {
                            let o = ((py * w + px) * 4) as usize;
                            assert_eq!(&ours[o..o + 4], &theirs[(y * 6 + x) as usize], "level {w}x{h} block ({i},{j}) texel ({x},{y})");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn gles_targets_cook_etc2_and_eac_normals() {
    let td = TestDir::new("etc2");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    gradient_png(&in_dir.join("wall_albedo.png"), 50, 38, false);
    gradient_png(&in_dir.join("wall_normal.png"), 50, 38, true);
    let mut cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    cfg.target = "android_gles".to_string();
    run_cook(&cfg).unwrap();
    let names = pak_names(&cfg.output);
    assert!(names.contains(&"textures/wall_albedo.etc2rgb".to_string()), "opaque colour uses ETC2 RGB8: {names:?}");
    assert!(names.contains(&"textures/wall_normal.eacrg".to_string()), "{names:?}");
    let pak = Pak::open(&cfg.output.join("cooked.apak"), None).unwrap();
    let blob = pak.get("textures/wall_albedo.etc2rgb").unwrap().unwrap();
    let levels = tex_codec::parse_mip_blob(&blob).unwrap();
    assert_eq!(levels.len(), 6);
    let (w, h, data) = levels[0];
    assert_eq!(data.len(), TexFormat::Etc2Rgb.level_bytes(w, h));
    let dec = tex_codec::decode_level(TexFormat::Etc2Rgb, w, h, data);
    assert_eq!(dec.len(), (w * h * 4) as usize);
}

#[test]
fn texture_settings_are_part_of_the_cache_key() {
    let td = TestDir::new("ddc_tex_key");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    gradient_png(&in_dir.join("a_albedo.png"), 32, 32, false);
    let cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    assert_eq!(run_cook(&cfg).unwrap()["cache"]["assets_cooked"], 1);
    let mut slow = cfg.clone();
    slow.texture_quality = TexQuality::Slow;
    let s = run_cook(&slow).unwrap();
    assert_eq!(s["cache"]["assets_cooked"], 1, "a new quality must not reuse the cached texture: {s}");
    let mut astc = cfg.clone();
    astc.texture_format = "astc8x8".to_string();
    let a = run_cook(&astc).unwrap();
    assert_eq!(a["cache"]["assets_cooked"], 1, "a new format must not reuse the cached texture");
    assert!(pak_names(&astc.output).contains(&"textures/a_albedo.astc8x8".to_string()));
    // Same settings again: served from the cache.
    let mut again = cfg.clone();
    again.force = true;
    assert_eq!(run_cook(&again).unwrap()["cache"]["assets_from_cache"], 1);
}

#[test]
fn texture_cook_is_byte_identical_over_three_runs() {
    let td = TestDir::new("tex_determinism");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    gradient_png(&in_dir.join("big_albedo.png"), 200, 130, false);
    gradient_png(&in_dir.join("big_normal.png"), 130, 90, true);
    for target in ["windows", "quest3"] {
        let mut first: Option<Vec<u8>> = None;
        for run in 0..3 {
            let mut cfg = quiet_cfg(&in_dir, &td.0.join(format!("out_{target}_{run}")));
            cfg.target = target.to_string();
            cfg.texture_dim = 4096;
            cfg.no_cache = true;
            run_cook(&cfg).unwrap();
            let bytes = fs::read(cfg.output.join("cooked.apak")).unwrap();
            match &first {
                None => first = Some(bytes),
                Some(f) => assert_eq!(&bytes, f, "{target} run {run} differs"),
            }
        }
    }
}

fn write_ktx2(path: &Path, vk_format: u32, w: u32, h: u32, levels: &[Vec<u8>]) {
    let n = levels.len();
    let dfd_off = 80 + 24 * n as u32;
    let mut off = (dfd_off + 4).next_multiple_of(16) as u64;
    let mut idx = Vec::new();
    for l in levels {
        idx.push(off);
        off = (off + l.len() as u64).next_multiple_of(16);
    }
    let header = ktx2::Header {
        format: ktx2::Format::new(vk_format),
        type_size: 1,
        pixel_width: w,
        pixel_height: h,
        pixel_depth: 0,
        layer_count: 0,
        face_count: 1,
        level_count: n as u32,
        supercompression_scheme: None,
        index: ktx2::Index { dfd_byte_offset: dfd_off, dfd_byte_length: 4, kvd_byte_offset: 0, kvd_byte_length: 0, sgd_byte_offset: 0, sgd_byte_length: 0 },
    };
    let mut out = header.as_bytes().to_vec();
    for (l, o) in levels.iter().zip(&idx) {
        out.extend_from_slice(&ktx2::LevelIndex { byte_offset: *o, byte_length: l.len() as u64, uncompressed_byte_length: l.len() as u64 }.as_bytes());
    }
    out.extend_from_slice(&4u32.to_le_bytes());
    for (l, o) in levels.iter().zip(&idx) {
        out.resize(*o as usize, 0);
        out.extend_from_slice(l);
    }
    out.resize(out.len() + 16, 0);
    fs::write(path, out).unwrap();
}

#[test]
fn compressed_ktx2_is_packed_without_reencoding() {
    let td = TestDir::new("ktx2");
    let in_dir = td.0.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    // Recognisable payloads: any re-encode would change them.
    let l0: Vec<u8> = (0..16 * 16).map(|i| (i * 13 % 251) as u8).collect(); // 8x8 BC7 = 4 blocks... 16x16 bytes = 16 blocks of 16 B => 16x16 texels
    let l1: Vec<u8> = (0..4 * 16).map(|i| (i * 7 % 241) as u8).collect(); // 8x8 texels = 4 blocks
    let l2: Vec<u8> = (0..16).map(|i| (i * 5 % 239) as u8).collect(); // 4x4
    write_ktx2(&in_dir.join("prebaked_albedo.ktx2"), 146, 16, 16, &[l0.clone(), l1.clone(), l2.clone()]);
    let cfg = quiet_cfg(&in_dir, &td.0.join("out"));
    let s = run_cook(&cfg).unwrap();
    assert_eq!(s["textures_cooked"], 1);
    let pak = Pak::open(&cfg.output.join("cooked.apak"), None).unwrap();
    let blob = pak.get("textures/prebaked_albedo.bc7").unwrap().unwrap();
    let levels = tex_codec::parse_mip_blob(&blob).unwrap();
    assert_eq!(levels.len(), 3);
    assert_eq!((levels[0].0, levels[0].1), (16, 16));
    assert_eq!(levels[0].2, &l0[..]);
    assert_eq!(levels[1].2, &l1[..]);
    assert_eq!(levels[2].2, &l2[..]);
    let m: Value = serde_json::from_slice(&pak.get("cook_manifest.json").unwrap().unwrap()).unwrap();
    assert_eq!(m["textures"][0]["passthrough"], true);
    assert_eq!(m["textures"][0]["srgb"], true);

    // A BC KTX2 aimed at an ASTC target cannot be packed as is: it is re-encoded instead.
    let mut quest = quiet_cfg(&in_dir, &td.0.join("out_quest"));
    quest.target = "quest3".to_string();
    // (the fake payload is not a decodable picture, so the fallback decode may fail; both outcomes
    // prove the BC bytes were not shipped to the ASTC target)
    if run_cook(&quest).is_ok() {
        let n = pak_names(&quest.output);
        assert!(!n.iter().any(|x| x.ends_with(".bc7")), "{n:?}");
    }
}
