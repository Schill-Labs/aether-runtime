use aether_render::asset_cook::ApakReader;
use aether_render::PlatformTarget;
use aether_studio::{
    enumerate_monitors, negotiate_present_mode, BackendPreference, MockDialogBridge,
    PresentModePreference, StudioApp, StudioConfig, TearOffKind, ViewportManager,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "aether_studio_test_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn new_app(dir: &std::path::Path, backend: BackendPreference, width: u32, height: u32) -> (StudioApp, Arc<MockDialogBridge>) {
    let dialogs = Arc::new(MockDialogBridge::new());
    let cfg = StudioConfig {
        width,
        height,
        backend,
        present_mode: PresentModePreference::Immediate,
        fps_cap: 240,
        workspace_dir: dir.to_path_buf(),
        offline: true,
        ..Default::default()
    };
    let app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        dialogs.clone(),
    )
    .expect("StudioApp::new_with_paths");
    (app, dialogs)
}

#[test]
fn present_mode_negotiation_matrix() {
    let full = [
        wgpu::PresentMode::Fifo,
        wgpu::PresentMode::Mailbox,
        wgpu::PresentMode::Immediate,
    ];
    assert_eq!(
        negotiate_present_mode(&full, PresentModePreference::Immediate),
        wgpu::PresentMode::Immediate
    );
    assert_eq!(
        negotiate_present_mode(&full, PresentModePreference::Mailbox),
        wgpu::PresentMode::Mailbox
    );
    assert_eq!(
        negotiate_present_mode(&full, PresentModePreference::Fifo),
        wgpu::PresentMode::Fifo
    );
    assert_eq!(
        negotiate_present_mode(&[wgpu::PresentMode::Fifo], PresentModePreference::Immediate),
        wgpu::PresentMode::Fifo
    );
}

#[test]
fn dx12_and_vulkan_4k_swapchain_tearoff_dnd_dialogs_and_apak_cook() {
    let dir = temp_test_dir("swapchain_os_cook");

    // 1. Multi-monitor enumeration
    let monitors = enumerate_monitors();
    assert!(!monitors.is_empty(), "expected at least 1 OS display monitor");
    assert!(monitors.iter().any(|m| m.is_primary));

    // 2. Test DX12 and Vulkan primary 4K window + PresentMode negotiation + resize + tear-off HWND lifecycle
    for backend_pref in [BackendPreference::Dx12, BackendPreference::Vulkan] {
        let sub_dir = dir.join(backend_pref.label());
        std::fs::create_dir_all(&sub_dir).expect("create backend subdir");
        let (mut app, _) = new_app(&sub_dir, backend_pref, 3840, 2160);

        let drop_q = Some(app.drop_queue.clone());
        let neg = app
            .viewport
            .open_primary_window(&app.config, false, drop_q)
            .expect("open primary swapchain window")
            .clone();

        assert!(
            !neg.supported_present_modes.is_empty(),
            "surface capabilities must report present modes on {:?}",
            backend_pref
        );
        assert_eq!(neg.primary_surface_present_mode, neg.negotiated_present_mode);
        assert_eq!(
            format!(
                "{:?}",
                app.viewport
                    .surface_renderer
                    .as_ref()
                    .expect("surface_renderer")
                    .present_mode()
            ),
            neg.negotiated_present_mode
        );
        assert!(neg.target_extent[0] > 0 && neg.target_extent[1] > 0);
        app.sync_gpu().expect("sync scene to swapchain renderer");

        // Spawn secondary tear-off viewport on monitor 0, render a frame, resize via surface.configure, and tear down cleanly
        let tear_id = app
            .viewport
            .spawn_tear_off(
                TearOffKind::SecondaryViewport,
                0,
                640,
                480,
                PresentModePreference::Immediate,
                false,
            )
            .expect("spawn tear-off viewport");
        assert_eq!(app.viewport.tear_offs.len(), 1);

        if let Some(sr) = &app.viewport.surface_renderer {
            let (dev, queue) = sr.device_queue();
            let tear = &mut app.viewport.tear_offs[0];
            tear.resize(dev, 800, 600);
            assert_eq!(tear.config.width, 800);
            assert_eq!(tear.config.height, 600);
            let _ = tear.render_frame(dev, queue, None, None);
        }
        assert!(app.viewport.close_tear_off(tear_id));
        assert!(app.viewport.tear_offs.is_empty());

        // Exercise primary resize (drop+reopen rule) + re-sync
        assert!(app
            .viewport
            .resize_primary(1280, 720, false)
            .expect("resize primary"));
        let post_resize_neg = app.viewport.negotiation.as_ref().expect("negotiation");
        assert_eq!(
            post_resize_neg.primary_surface_present_mode,
            post_resize_neg.negotiated_present_mode
        );
        assert_eq!(
            format!(
                "{:?}",
                app.viewport
                    .surface_renderer
                    .as_ref()
                    .expect("surface_renderer after resize")
                    .present_mode()
            ),
            post_resize_neg.negotiated_present_mode
        );
        app.mark_force_resync();
        assert!(app.sync_gpu().expect("resync after primary resize"));

        drop(app);
    }

    // 3. OS Dialog Bridge (MockDialogBridge) + Drag-and-Drop Queue + OBJ Import + Encrypted .apak Cook
    let io_dir = dir.join("io_cook");
    std::fs::create_dir_all(&io_dir).expect("create io_cook dir");
    let (mut app, dialogs) = new_app(&io_dir, BackendPreference::Dx12, 1280, 720);
    app.viewport.open_offscreen(&app.config).expect("open offscreen");

    // Write a valid Wavefront .obj triangle fixture
    let obj_path = io_dir.join("triangle_prop.obj");
    std::fs::write(
        &obj_path,
        "o TriangleProp\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 0 1\nf 1//1 2//1 3//1\n",
    )
    .expect("write .obj");

    // Write a minimal valid binary glTF 2.0 (.glb) single-triangle fixture
    let glb_path = io_dir.join("triangle_prop.glb");
    write_minimal_triangle_glb(&glb_path);

    // Mock OS Open/Import/Save dialogs
    let saved_aether = io_dir.join("dialog_saved.aether");
    dialogs.push_save_response(Some(saved_aether.clone()));
    assert!(app.save_aether_dialog().expect("save dialog"));
    assert!(saved_aether.exists());

    dialogs.push_open_response(Some(obj_path.clone()));
    let imported_via_dialog = app.import_asset_dialog().expect("import dialog");
    assert!(!imported_via_dialog.is_empty());

    // Queue Drag-and-Drop .glb, .obj, and .aether files via DropQueue
    app.drop_queue.push(glb_path.clone());
    app.drop_queue.push(obj_path.clone());
    app.drop_queue.push(saved_aether.clone());
    let drop_results = app.process_drop_queue();
    assert_eq!(drop_results.len(), 3);
    assert!(drop_results[..2].iter().all(|r| r.ok));
    // The two imports are unsaved work, so the scene file only replaces it after the prompt is answered.
    assert!(!drop_results[2].ok, "unsaved work was discarded without asking");
    assert!(app.unsaved.is_some(), "the scene drop must open the prompt");
    app.resolve_unsaved(aether_studio::guard::UnsavedChoice::Discard);

    // Cook encrypted .apak from UnifiedScene and verify with ApakReader
    let cook_dir = io_dir.join("cooked_out");
    let key = [0x5Au8; 32];
    let cook_val = app
        .asset_browser
        .cook_apak_package(
            &mut app.host,
            &cook_dir,
            Some(key),
            PlatformTarget::PcDx12Ultra,
            32,
        )
        .expect("cook encrypted apak");
    assert_eq!(cook_val["ok"].as_bool(), Some(true));

    let pak_path = cook_dir.join("game.apak");
    assert!(pak_path.exists(), "cooked game.apak must exist");
    assert!(cook_dir.join("aether_manifest.json").exists());
    assert!(cook_dir.join("platform_config.json").exists());

    let pak_bytes = std::fs::read(&pak_path).expect("read game.apak");
    let reader = ApakReader::open_encrypted(&pak_bytes, &key).expect("open encrypted .apak");
    assert!(
        reader
            .get("scene.aether")
            .expect("read scene.aether from apak")
            .is_some(),
        "cooked .apak must contain scene.aether"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tearoff_survives_primary_resize_on_dx12_and_vulkan() {
    let dir = temp_test_dir("tearoff_primary_resize");
    for backend_pref in [BackendPreference::Dx12, BackendPreference::Vulkan] {
        let sub_dir = dir.join(backend_pref.label());
        std::fs::create_dir_all(&sub_dir).expect("create backend subdir");
        let (mut app, _) = new_app(&sub_dir, backend_pref, 1280, 720);

        app.viewport
            .open_primary_window(&app.config, false, None)
            .expect("open primary swapchain window");
        app.sync_gpu().expect("initial sync");

        let tear_id = app
            .viewport
            .spawn_tear_off(
                TearOffKind::SecondaryViewport,
                0,
                640,
                480,
                PresentModePreference::Immediate,
                false,
            )
            .expect("spawn tear-off viewport");
        assert_eq!(app.viewport.tear_offs.len(), 1);

        if let Some(sr) = &app.viewport.surface_renderer {
            let (dev, queue) = sr.device_queue();
            app.viewport.tear_offs[0]
                .render_frame(dev, queue, None, None)
                .expect("tear-off render before primary resize");
        }

        // Resize primary while tear-off window remains open (recreates device/queue & tear-off surfaces)
        assert!(app
            .viewport
            .resize_primary(1600, 900, false)
            .expect("resize_primary with open tear-off"));
        app.mark_force_resync();
        assert!(app.sync_gpu().expect("resync after resize_primary"));

        assert_eq!(app.viewport.tear_offs.len(), 1);
        assert!(
            app.viewport.tear_offs[0].surface.is_some(),
            "tear-off surface must be recreated after primary resize"
        );

        let (new_dev, new_queue) = app
            .viewport
            .surface_renderer
            .as_ref()
            .expect("surface_renderer present")
            .device_queue();
        app.viewport.tear_offs[0]
            .render_frame(new_dev, new_queue, None, None)
            .expect("tear-off render on new device after primary resize must succeed");
        app.viewport.tear_offs[0].resize(new_dev, 800, 600);
        app.viewport.tear_offs[0]
            .render_frame(new_dev, new_queue, None, None)
            .expect("tear-off render after secondary resize on new device");

        assert!(app.viewport.close_tear_off(tear_id));
        drop(app);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spawn_tearoff_without_active_device_returns_err() {
    let mut vm = ViewportManager::new(BackendPreference::Dx12);
    let res = vm.spawn_tear_off(
        TearOffKind::SecondaryViewport,
        0,
        640,
        480,
        PresentModePreference::Immediate,
        false,
    );
    assert!(
        res.is_err(),
        "spawn_tear_off without an active device must return Err"
    );
    assert!(vm.tear_offs.is_empty());
}

fn write_minimal_triangle_glb(path: &std::path::Path) {
    // 3 vertices * 3 floats (36 bytes) + 3 u16 indices (6 bytes, padded to 8) = 44 bytes BIN
    let mut bin = Vec::new();
    for pos in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for f in pos {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    for idx in [0u16, 1, 2] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let json_str = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],"meshes":[{{"name":"GlbTri","primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}],"scene":0}}"#,
        bin.len()
    );
    let mut json_bytes = json_str.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // JSON
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // BIN
    glb.extend_from_slice(&bin);
    std::fs::write(path, &glb).expect("write .glb");
}
