//! GPU perception ("eyes"), ground-truth ID-buffer verification, image diff,
//! deterministic headless playtest, replay divergence, and adversarial error tests.
//!
//! All GPU tests assert `gpu == true` and FAIL LOUDLY if the GPU path did not run.

use aether_host::{AppConfig, NativeAgentSession};
use glam::{Vec3, Vec4};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

struct TestOutGuard {
    rel_dir: String,
    abs_dir: PathBuf,
}

impl TestOutGuard {
    fn new(tag: &str) -> Self {
        let rel_dir = format!(
            "evidence/agent/eyes/_test_tmp/{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let abs_dir = project_root().join(&rel_dir);
        let _ = fs::create_dir_all(&abs_dir);
        Self { rel_dir, abs_dir }
    }

    fn rel(&self, name: &str) -> String {
        format!("{}/{name}", self.rel_dir)
    }

    fn abs(&self, name: &str) -> PathBuf {
        self.abs_dir.join(name)
    }
}

impl Drop for TestOutGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.abs_dir);
    }
}

fn open_gpu_session(width: u32, height: u32) -> Box<NativeAgentSession> {
    let mut session = NativeAgentSession::open_boxed(AppConfig {
        width,
        height,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan GPU NativeAgentSession");
    let status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(
        status["gpu"],
        json!(true),
        "GPU path MUST run on this machine (no silent early return): status={status}"
    );
    session
}

fn find_entity_id_by_name(session: &NativeAgentSession, name: &str) -> u64 {
    session
        .unified_bridge()
        .scene
        .entities
        .values()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .map(|e| e.id.0)
        .unwrap_or_else(|| panic!("entity '{name}' not found in UnifiedScene"))
}

fn build_ground_truth_box_scene(session: &mut NativeAgentSession) -> (u64, u64, u64) {
    session.call("clear", json!({})).unwrap();
    // Place front_box at (0, 0, 0) scale 2x2x2 (front face at z = +1.0)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "front_box",
                "pos": [0.0, 0.0, 0.0],
                "scale": [2.0, 2.0, 2.0],
                "preset": "gold_emit"
            }),
        )
        .unwrap();
    let front_id = find_entity_id_by_name(session, "front_box");

    // Place side_box at (3.2, 0, 0) scale 1.2x1.2x1.2
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "side_box",
                "pos": [3.2, 0.0, 0.0],
                "scale": [1.2, 1.2, 1.2],
                "preset": "teal_glass"
            }),
        )
        .unwrap();
    let side_id = find_entity_id_by_name(session, "side_box");

    // Place hidden_box directly behind front_box at (0, 0, -4.0) scale 1.0x1.0x1.0 (completely occluded)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "hidden_box",
                "pos": [0.0, 0.0, -4.0],
                "scale": [1.0, 1.0, 1.0],
                "preset": "metal_dark"
            }),
        )
        .unwrap();
    let hidden_id = find_entity_id_by_name(session, "hidden_box");

    // Spawn a named camera entity at (0, 0, 6) looking toward -Z (origin)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "cam_front",
                "pos": [0.0, 0.0, 6.0],
                "kind": "camera"
            }),
        )
        .unwrap();
    let cam_id = find_entity_id_by_name(session, "cam_front");
    if let Some(ent) = session
        .unified_bridge_mut()
        .scene
        .get_mut(aether_host::EntityId(cam_id))
    {
        ent.mesh = None;
        ent.camera = Some(aether_core::world_doc::CameraDef {
            fov_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
            is_primary: true,
            ..Default::default()
        });
    }
    session.unified_bridge_mut().scene.propagate_transforms();
    session.sync_scene_to_gpu().unwrap();

    (front_id, side_id, hidden_id)
}

#[test]
fn gpu_capture_frame_and_buffers_on_real_scene() {
    let out = TestOutGuard::new("capture_frame_and_buffers");
    let mut session = open_gpu_session(320, 180);

    // Import real glTF asset from this repo
    let lantern_path = project_root().join("public/scenes/photoreal-studio/Lantern.glb");
    let imported = session
        .call(
            "native_import_asset",
            json!({ "path": lantern_path.display().to_string(), "normalize_extent": 4.0 }),
        )
        .unwrap();
    assert!(imported["imported"]["triangles"].as_u64().unwrap() > 1000);

    let cam_before = session.call("native_engine_introspect", json!({})).unwrap()["camera"].clone();

    // Default resolution capture_frame
    let f1 = session
        .call(
            "capture_frame",
            json!({ "camera": "active", "path": out.rel("lantern_320.png") }),
        )
        .unwrap();
    assert_eq!(f1["gpu"], json!(true));
    assert_eq!(f1["width"], json!(320));
    assert_eq!(f1["height"], json!(180));
    assert!(f1["png_bytes"].as_u64().unwrap() > 200);
    assert_eq!(f1["sha256"].as_str().unwrap().len(), 64);
    assert!(f1["frame_ms"].as_f64().unwrap() > 0.0);
    let png_bytes = fs::read(out.abs("lantern_320.png")).unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Inline base64 thumbnail check (Finding 5: remote MCP client visibility with size cap)
    let f_thumb = session
        .call(
            "capture_frame",
            json!({
                "camera": "active",
                "width": 320,
                "height": 180,
                "inline_thumbnail": true,
                "thumbnail_max_dim": 128,
                "path": out.rel("lantern_thumb.png")
            }),
        )
        .unwrap();
    let thumb = &f_thumb["thumbnail"];
    assert_eq!(thumb["mime_type"], json!("image/png"));
    assert!(thumb["width"].as_u64().unwrap() <= 128);
    assert!(thumb["height"].as_u64().unwrap() <= 128);
    let thumb_len = thumb["png_bytes"].as_u64().unwrap() as usize;
    assert!(thumb_len > 64 && thumb_len <= 131_072);
    assert_eq!(thumb["max_bytes_cap"], json!(131_072));
    let decoded_thumb = decode_base64(thumb["base64"].as_str().unwrap());
    assert_eq!(decoded_thumb.len(), thumb_len);
    assert!(decoded_thumb.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Custom resolution capture_frame (native GPU 640x360) with explicit camera
    let f2 = session
        .call(
            "capture_frame",
            json!({
                "camera": { "eye": [2.2, 2.0, 4.0], "target": [0.0, 1.5, 0.0], "fovy_deg": 45.0 },
                "width": 640,
                "height": 360,
                "path": out.rel("lantern_640.png")
            }),
        )
        .unwrap();
    assert_eq!(f2["gpu"], json!(true));
    assert_eq!(f2["width"], json!(640));
    assert_eq!(f2["height"], json!(360));
    assert!(f2["png_bytes"].as_u64().unwrap() > 500);
    assert_ne!(f1["sha256"], f2["sha256"]);

    // Verify live camera was NOT mutated
    let cam_after = session.call("native_engine_introspect", json!({})).unwrap()["camera"].clone();
    assert_eq!(cam_before, cam_after);

    // capture_buffers (depth, object_id, world_normal)
    let bufs = session
        .call(
            "capture_buffers",
            json!({
                "camera": "active",
                "width": 320,
                "height": 180,
                "out_dir": out.rel("buffers")
            }),
        )
        .unwrap();
    assert_eq!(bufs["gpu"], json!(true));
    assert!(bufs["visible_entity_count"].as_u64().unwrap() >= 1);
    assert!(bufs["buffers"]["depth"]["valid_pixels"].as_u64().unwrap() > 100);
    assert!(bufs["buffers"]["depth"]["max_m"].as_f64().unwrap() > 0.1);
    assert!(bufs["buffers"]["object_id"]["unique_entities"].as_u64().unwrap() >= 1);
    assert!(out.abs("buffers/depth.png").is_file());
    assert!(out.abs("buffers/object_id.png").is_file());
    assert!(out.abs("buffers/world_normal.png").is_file());
}

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("invalid base64 byte {b}"),
        }
    }
    let bytes = input.as_bytes();
    assert_eq!(bytes.len() % 4, 0, "base64 length must be multiple of 4");
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    for &[c0, c1, c2, c3] in chunks {
        let v0 = u32::from(val(c0));
        let v1 = u32::from(val(c1));
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        if c2 != b'=' {
            let v2 = u32::from(val(c2));
            out.push((((v1 & 0x0f) << 4) | (v2 >> 2)) as u8);
            if c3 != b'=' {
                let v3 = u32::from(val(c3));
                out.push((((v2 & 0x03) << 6) | v3) as u8);
            }
        }
    }
    out
}

fn decode_png_rgba(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().expect("decode png header");
    let mut raw = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut raw).expect("decode png frame");
    let px = (info.width as usize) * (info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw[..px * 4].to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(px * 4);
            let (chunks, _) = raw[..px * 3].as_chunks::<3>();
            for &[r, g, b] in chunks {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        other => panic!("unexpected png color type {other:?}"),
    };
    (rgba, info.width, info.height)
}

/// Independent analytic screen-space bounding box of an axis-aligned box
/// `(center, scale)` projected through a right-handed perspective camera.
#[allow(clippy::too_many_arguments)]
fn analytic_box_screen_bbox(
    center: [f32; 3],
    scale: [f32; 3],
    eye: [f32; 3],
    target: [f32; 3],
    up: [f32; 3],
    fovy_deg: f32,
    znear: f32,
    zfar: f32,
    width: u32,
    height: u32,
) -> [f32; 4] {
    let aspect = width as f32 / height as f32;
    let view = glam::camera::rh::view::look_at_mat4(
        Vec3::from_array(eye),
        Vec3::from_array(target),
        Vec3::from_array(up),
    );
    let proj = glam::camera::rh::proj::directx::perspective(
        fovy_deg.to_radians(),
        aspect,
        znear,
        zfar,
    );
    let vp = proj * view;

    let hx = scale[0] * 0.5;
    let hy = scale[1] * 0.5;
    let hz = scale[2] * 0.5;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for sx in [-1.0f32, 1.0] {
        for sy in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                let p = Vec4::new(
                    center[0] + sx * hx,
                    center[1] + sy * hy,
                    center[2] + sz * hz,
                    1.0,
                );
                let clip = vp * p;
                assert!(clip.w > 0.0, "box corner behind camera");
                let ndc = clip.truncate() / clip.w;
                let px = (ndc.x * 0.5 + 0.5) * width as f32;
                let py = (0.5 - ndc.y * 0.5) * height as f32;
                min_x = min_x.min(px);
                min_y = min_y.min(py);
                max_x = max_x.max(px);
                max_y = max_y.max(py);
            }
        }
    }
    [
        min_x.clamp(0.0, (width - 1) as f32),
        min_y.clamp(0.0, (height - 1) as f32),
        max_x.clamp(0.0, (width - 1) as f32),
        max_y.clamp(0.0, (height - 1) as f32),
    ]
}

#[test]
fn gpu_query_screen_matches_analytic_projection_and_occlusion() {
    let mut session = open_gpu_session(320, 180);
    let (front_id, side_id, hidden_id) = build_ground_truth_box_scene(&mut session);

    let qs = session
        .call(
            "query_screen",
            json!({ "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(qs["gpu"], json!(true));
    assert_eq!(qs["source"], json!("gpu_object_id_buffer"));

    let entities = qs["entities"].as_array().unwrap();
    let find_ent = |id: u64| -> Option<&Value> {
        entities.iter().find(|e| e["entity_id"].as_u64() == Some(id))
    };

    let front_e = find_ent(front_id).expect("front_box must be visible");
    let side_e = find_ent(side_id).expect("side_box must be visible");
    assert!(
        find_ent(hidden_id).is_none(),
        "hidden_box behind front_box MUST be occluded (not guessed from transforms): {entities:?}"
    );

    // Independent non-circular analytic screen projection of the box corners (camera cam_front).
    let eye = [0.0, 0.0, 6.0];
    let target = [0.0, 0.0, 1.0];
    let up = [0.0, 1.0, 0.0];
    let front_analytic = analytic_box_screen_bbox(
        [0.0, 0.0, 0.0],
        [2.0, 2.0, 2.0],
        eye,
        target,
        up,
        50.0,
        0.1,
        200.0,
        320,
        180,
    );
    let side_analytic = analytic_box_screen_bbox(
        [3.2, 0.0, 0.0],
        [1.2, 1.2, 1.2],
        eye,
        target,
        up,
        50.0,
        0.1,
        200.0,
        320,
        180,
    );
    let hidden_analytic = analytic_box_screen_bbox(
        [0.0, 0.0, -4.0],
        [1.0, 1.0, 1.0],
        eye,
        target,
        up,
        50.0,
        0.1,
        200.0,
        320,
        180,
    );

    // Confirm analytically that hidden_box projects strictly inside front_box.
    assert!(hidden_analytic[0] > front_analytic[0] && hidden_analytic[2] < front_analytic[2]);
    assert!(hidden_analytic[1] > front_analytic[1] && hidden_analytic[3] < front_analytic[3]);

    // Compare GPU query_screen bboxes against analytic corner projections (within <= 2 px).
    let front_bbox: Vec<f32> = front_e["bbox_px"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    for i in 0..4 {
        assert!(
            (front_bbox[i] - front_analytic[i]).abs() <= 2.0,
            "front_box bbox_px[{i}]={} diverges from analytic {} by > 2 px",
            front_bbox[i],
            front_analytic[i]
        );
    }

    // For centered front_box, screen silhouette is an exact axis-aligned rectangle of its front face.
    let analytic_front_area =
        f64::from((front_analytic[2] - front_analytic[0]).max(0.0))
            * f64::from((front_analytic[3] - front_analytic[1]).max(0.0));
    let analytic_front_cov = (analytic_front_area / (320.0 * 180.0)) * 100.0;
    let actual_front_cov = front_e["coverage_pct"].as_f64().unwrap();
    assert!(
        (actual_front_cov - analytic_front_cov).abs() <= 0.5,
        "front_box coverage_pct={actual_front_cov} diverges from analytic {analytic_front_cov}"
    );

    let side_bbox: Vec<f32> = side_e["bbox_px"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    for i in 0..4 {
        assert!(
            (side_bbox[i] - side_analytic[i]).abs() <= 2.0,
            "side_box bbox_px[{i}]={} diverges from analytic {} by > 2 px",
            side_bbox[i],
            side_analytic[i]
        );
    }
}

#[test]
fn gpu_beauty_silhouette_matches_id_mask_iou_and_can_fail() {
    let out = TestOutGuard::new("beauty_vs_id_iou");
    let mut session = open_gpu_session(320, 180);

    let compute_iou = |beauty_rgba: &[u8], bg_rgba: &[u8], id_raw: &[u8], thresh: u8| -> f64 {
        let px = beauty_rgba.len() / 4;
        assert_eq!(id_raw.len(), px * 8);
        let mut inter = 0u64;
        let mut uni = 0u64;
        for i in 0..px {
            let o = i * 4;
            let dr = beauty_rgba[o].abs_diff(bg_rgba[o]);
            let dg = beauty_rgba[o + 1].abs_diff(bg_rgba[o + 1]);
            let db = beauty_rgba[o + 2].abs_diff(bg_rgba[o + 2]);
            let beauty_fg = dr.max(dg).max(db) > thresh;
            let io = i * 8;
            let eid = u64::from_le_bytes(id_raw[io..io + 8].try_into().unwrap());
            let id_fg = eid != 0;
            if beauty_fg && id_fg {
                inter += 1;
            }
            if beauty_fg || id_fg {
                uni += 1;
            }
        }
        assert!(uni > 500, "foreground union too small ({uni})");
        inter as f64 / uni as f64
    };

    // Part A: Floating matte boxes against pure sky (bottom ray tilts upward, zero ground plane in frustum).
    let cam = json!({ "eye": [0.0, 2.0, 6.0], "target": [0.0, 5.5, 0.0], "fovy_deg": 40.0 });
    let shifted_cam = json!({ "eye": [3.0, 3.0, 6.0], "target": [3.0, 5.5, 0.0], "fovy_deg": 40.0 });

    session.call("clear", json!({})).unwrap();
    session.sync_scene_to_gpu().unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": cam, "width": 320, "height": 180, "path": out.rel("bg_320.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": cam, "width": 480, "height": 270, "path": out.rel("bg_480.png") }),
        )
        .unwrap();
    let (bg_320, _, _) = decode_png_rgba(&fs::read(out.abs("bg_320.png")).unwrap());
    let (bg_480, _, _) = decode_png_rgba(&fs::read(out.abs("bg_480.png")).unwrap());

    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "front_box",
                "pos": [0.0, 5.5, 0.0],
                "scale": [2.0, 2.0, 2.0],
                "preset": "metal_dark"
            }),
        )
        .unwrap();
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "side_box",
                "pos": [2.4, 5.5, 0.0],
                "scale": [1.2, 1.2, 1.2],
                "preset": "metal_dark"
            }),
        )
        .unwrap();
    session.sync_scene_to_gpu().unwrap();

    // 1. Native resolution 320x180 beauty vs ID mask IoU >= 0.90.
    session
        .call(
            "capture_frame",
            json!({ "camera": cam, "width": 320, "height": 180, "path": out.rel("fg_320.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_buffers",
            json!({ "camera": cam, "width": 320, "height": 180, "buffers": ["object_id"], "out_dir": out.rel("id_320") }),
        )
        .unwrap();
    let (fg_320, _, _) = decode_png_rgba(&fs::read(out.abs("fg_320.png")).unwrap());
    let id_320 = fs::read(out.abs("id_320/object_id.u64")).unwrap();
    let iou_320 = compute_iou(&fg_320, &bg_320, &id_320, 8);
    assert!(iou_320 >= 0.90, "320x180 beauty vs ID mask IoU={iou_320:.4} < 0.90");

    // 2. Custom secondary-renderer resolution 480x270 beauty vs ID mask IoU >= 0.90.
    session
        .call(
            "capture_frame",
            json!({ "camera": cam, "width": 480, "height": 270, "path": out.rel("fg_480.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_buffers",
            json!({ "camera": cam, "width": 480, "height": 270, "buffers": ["object_id"], "out_dir": out.rel("id_480") }),
        )
        .unwrap();
    let (fg_480, _, _) = decode_png_rgba(&fs::read(out.abs("fg_480.png")).unwrap());
    let id_480 = fs::read(out.abs("id_480/object_id.u64")).unwrap();
    let iou_480 = compute_iou(&fg_480, &bg_480, &id_480, 8);
    assert!(iou_480 >= 0.90, "480x270 secondary beauty vs ID mask IoU={iou_480:.4} < 0.90");

    // 3. Negative control proving the test can fail: shifted-camera ID mask vs unshifted beauty -> IoU < 0.50.
    session
        .call(
            "capture_buffers",
            json!({ "camera": shifted_cam, "width": 320, "height": 180, "buffers": ["object_id"], "out_dir": out.rel("id_shifted") }),
        )
        .unwrap();
    let id_shifted = fs::read(out.abs("id_shifted/object_id.u64")).unwrap();
    let iou_shifted = compute_iou(&fg_320, &bg_320, &id_shifted, 8);
    assert!(
        iou_shifted < 0.50,
        "negative control shifted-camera IoU={iou_shifted:.4} should be < 0.50"
    );

    // Part B: Real Lantern.glb secondary-renderer state parity (snapshot_default_ground = false + sky/clear).
    let lantern_path = project_root().join("public/scenes/photoreal-studio/Lantern.glb");
    session
        .call(
            "native_import_asset",
            json!({ "path": lantern_path.display().to_string(), "normalize_extent": 4.0 }),
        )
        .unwrap();

    session
        .call(
            "capture_frame",
            json!({ "camera": "active", "width": 320, "height": 180, "path": out.rel("lantern_320.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_buffers",
            json!({ "camera": "active", "width": 320, "height": 180, "buffers": ["object_id"], "out_dir": out.rel("lantern_id_320") }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "active", "width": 480, "height": 270, "path": out.rel("lantern_480.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_buffers",
            json!({ "camera": "active", "width": 480, "height": 270, "buffers": ["object_id"], "out_dir": out.rel("lantern_id_480") }),
        )
        .unwrap();
    let l_shifted_cam = json!({ "eye": [5.0, 4.0, 5.0], "target": [2.5, 1.5, 0.0], "fovy_deg": 45.0 });
    session
        .call(
            "capture_buffers",
            json!({ "camera": l_shifted_cam, "width": 320, "height": 180, "buffers": ["object_id"], "out_dir": out.rel("lantern_id_shifted") }),
        )
        .unwrap();

    // Hide Lantern entities while preserving exact imported_scene renderer state (snapshot_default_ground=false, sky, clear)
    // to capture exact background frames at 320x180 and 480x270.
    for ent in session.unified_bridge_mut().scene.entities.values_mut() {
        ent.visible = false;
    }
    session.sync_scene_to_gpu().unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "active", "width": 320, "height": 180, "path": out.rel("lantern_bg_320.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "active", "width": 480, "height": 270, "path": out.rel("lantern_bg_480.png") }),
        )
        .unwrap();

    let (l_320, _, _) = decode_png_rgba(&fs::read(out.abs("lantern_320.png")).unwrap());
    let (l_bg_320, _, _) = decode_png_rgba(&fs::read(out.abs("lantern_bg_320.png")).unwrap());
    let l_id_320 = fs::read(out.abs("lantern_id_320/object_id.u64")).unwrap();
    let l_iou_320 = compute_iou(&l_320, &l_bg_320, &l_id_320, 8);
    assert!(l_iou_320 >= 0.85, "Lantern 320x180 beauty vs ID IoU={l_iou_320:.4} < 0.85");

    let (l_480, _, _) = decode_png_rgba(&fs::read(out.abs("lantern_480.png")).unwrap());
    let (l_bg_480, _, _) = decode_png_rgba(&fs::read(out.abs("lantern_bg_480.png")).unwrap());
    let l_id_480 = fs::read(out.abs("lantern_id_480/object_id.u64")).unwrap();
    let l_iou_480 = compute_iou(&l_480, &l_bg_480, &l_id_480, 8);
    assert!(
        l_iou_480 >= 0.85,
        "Lantern 480x270 secondary beauty vs ID IoU={l_iou_480:.4} < 0.85"
    );

    let l_id_shifted = fs::read(out.abs("lantern_id_shifted/object_id.u64")).unwrap();
    let l_iou_shifted = compute_iou(&l_320, &l_bg_320, &l_id_shifted, 8);
    assert!(
        l_iou_shifted < 0.50,
        "Lantern negative control shifted-camera IoU={l_iou_shifted:.4} should be < 0.50"
    );
}

#[test]
fn gpu_unrendered_missing_mesh_and_greybox_brushes() {
    let mut session = open_gpu_session(320, 180);
    session.call("clear", json!({})).unwrap();

    // 1. Entity with a missing mesh key MUST NOT draw a fake cube; it must appear in unrendered_entities.
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "missing_mesh_box",
                "pos": [0.0, 0.0, 0.0],
                "scale": [2.0, 2.0, 2.0]
            }),
        )
        .unwrap();
    let missing_id = find_entity_id_by_name(&session, "missing_mesh_box");
    session
        .unified_bridge_mut()
        .scene
        .get_mut(aether_host::EntityId(missing_id))
        .unwrap()
        .mesh
        .as_mut()
        .unwrap()
        .asset_path = "nonexistent:missing_mesh_key".to_string();
    session.unified_bridge_mut().scene.propagate_transforms();
    session.sync_scene_to_gpu().unwrap();

    let cam = json!({ "eye": [0.0, 1.0, 6.0], "target": [0.0, 1.0, 0.0], "fovy_deg": 50.0 });
    let qs1 = session
        .call("query_screen", json!({ "camera": cam, "width": 320, "height": 180 }))
        .unwrap();
    assert!(
        qs1["entities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["entity_id"].as_u64() != Some(missing_id)),
        "missing-mesh entity must NOT be rendered as a fake primitive:cube"
    );
    let unrendered = qs1["unrendered_entities"].as_array().unwrap();
    assert!(
        unrendered.iter().any(|u| {
            u["entity_id"].as_u64() == Some(missing_id)
                && u["mesh_key"] == json!("nonexistent:missing_mesh_key")
        }),
        "missing-mesh entity must be reported in unrendered_entities: {unrendered:?}"
    );

    // 2. Greybox brush created via native_greybox MUST be rendered in the G-buffer and pickable.
    session
        .call(
            "native_greybox",
            json!({
                "action": "spawn_brush",
                "kind": "box",
                "id": "gb_wall",
                "position": [0.0, 0.0, 0.0],
                "size": [2.0, 2.0, 2.0]
            }),
        )
        .unwrap();
    let qs2 = session
        .call("query_screen", json!({ "camera": cam, "width": 320, "height": 180 }))
        .unwrap();
    let gb_entry = qs2["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == json!("gb_wall"))
        .expect("greybox brush gb_wall must be visible in query_screen");
    assert!(gb_entry["pixel_count"].as_u64().unwrap() > 500);
    let bbox = gb_entry["bbox_px"].as_array().unwrap();
    let pick_x = (bbox[0].as_u64().unwrap() + bbox[2].as_u64().unwrap()) / 2;
    let pick_y = (bbox[1].as_u64().unwrap() + bbox[3].as_u64().unwrap()) / 2;

    let hit = session
        .call("pick", json!({ "x": pick_x, "y": pick_y, "camera": cam, "width": 320, "height": 180 }))
        .unwrap();
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["entity_name"], json!("gb_wall"));
}

#[test]
fn gpu_pick_returns_entity_world_pos_normal_and_material() {
    let mut session = open_gpu_session(320, 180);
    let (front_id, _side_id, _hidden_id) = build_ground_truth_box_scene(&mut session);

    // Pick center of screen (160, 90) -> must hit front face of front_box at z = +1.0, normal = (0, 0, 1)
    let hit = session
        .call(
            "pick",
            json!({ "x": 160, "y": 90, "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(hit["gpu"], json!(true));
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["entity_id"].as_u64(), Some(front_id));
    assert_eq!(hit["entity_name"], json!("front_box"));

    let wp = hit["world_position"].as_array().unwrap();
    let wx = wp[0].as_f64().unwrap();
    let wy = wp[1].as_f64().unwrap();
    let wz = wp[2].as_f64().unwrap();
    assert!(wx.abs() < 0.1, "expected wx near 0, got {wx}");
    assert!(wy.abs() < 0.1, "expected wy near 0, got {wy}");
    assert!((wz - 1.0).abs() < 0.05, "expected front face wz near 1.0, got {wz}");

    let wn = hit["world_normal"].as_array().unwrap();
    assert!(wn[2].as_f64().unwrap() > 0.99, "expected normal +Z toward camera, got {wn:?}");
    assert_eq!(hit["material"]["preset"], json!("gold_emit"));

    // Pick top-left corner (2, 2) -> sky miss
    let miss = session
        .call(
            "pick",
            json!({ "x": 2, "y": 2, "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(miss["hit"], json!(false));
    assert!(miss["entity_id"].is_null());
}

#[test]
fn gpu_compare_image_ssim_heatmap_and_top_regions() {
    let out = TestOutGuard::new("compare_image");
    let mut session = open_gpu_session(320, 180);
    let (_front_id, side_id, _hidden_id) = build_ground_truth_box_scene(&mut session);

    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("a.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("a2.png") }),
        )
        .unwrap();

    // Identical images -> SSIM == 1.0, MAE == 0.0
    let same = session
        .call(
            "compare_image",
            json!({
                "captured_path": out.rel("a.png"),
                "reference_path": out.rel("a2.png"),
                "heatmap_path": out.rel("diff_same.png")
            }),
        )
        .unwrap();
    assert!(same["ssim"].as_f64().unwrap() >= 0.9999);
    assert_eq!(same["mae"].as_f64().unwrap(), 0.0);

    // Move side_box to the left side of screen -> significant diff
    session
        .call(
            "native_scene_graph",
            json!({ "action": "set_transform", "id": side_id, "pos": [-3.2, 0.5, 0.0] }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("b.png") }),
        )
        .unwrap();

    let diff = session
        .call(
            "compare_image",
            json!({
                "captured_path": out.rel("b.png"),
                "reference_path": out.rel("a.png"),
                "heatmap_path": out.rel("diff_moved.png"),
                "grid_cols": 8,
                "grid_rows": 8,
                "top_k": 5
            }),
        )
        .unwrap();
    assert!(diff["ssim"].as_f64().unwrap() < 0.995, "expected ssim drop, got {}", diff["ssim"]);
    assert!(diff["changed_pixel_pct"].as_f64().unwrap() > 0.5);
    assert!(out.abs("diff_moved.png").is_file());
    let top = diff["top_regions"].as_array().unwrap();
    assert_eq!(top.len(), 5);
    assert!(top[0]["mean_diff"].as_f64().unwrap() > 1.0);
}

#[test]
fn playtest_run_passes_real_scene_fails_when_broken_and_is_deterministic_10x() {
    let out = TestOutGuard::new("playtest_run");
    let mut session = open_gpu_session(160, 90);

    let pass_args = json!({
        "scene": "public/scenes/agent_demo.json",
        "ticks": 180,
        "dt": 1.0 / 60.0,
        "seed": 7,
        "inputs": [
            { "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }
        ],
        "assertions": [
            { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
            { "kind": "position_in_bounds", "entity": "player_start", "min": [-2.0, -0.5, -10.0], "max": [2.0, 2.0, -6.0] },
            { "kind": "health", "entity": "player_start", "op": "eq", "value": 100.0 },
            { "kind": "event_fired", "event": "goal_reached", "expected": true, "min_count": 1 },
            { "kind": "outcome", "expected": "won" }
        ],
        "record_path": out.rel("orb_rush_recording.json")
    });

    let first = session.call("playtest_run", pass_args.clone()).unwrap();
    assert_eq!(first["passed"], json!(true), "assertions={}", first["assertions"]);
    assert_eq!(first["outcome"], json!("won"));
    let h0 = first["world_hash"].as_str().unwrap().to_string();
    assert_eq!(h0.len(), 64);

    // Determinism: 10 runs -> 1 identical hash
    for i in 1..10 {
        let run = session.call("playtest_run", pass_args.clone()).unwrap();
        assert_eq!(
            run["world_hash"].as_str().unwrap(),
            h0,
            "run {i} produced different world_hash"
        );
    }

    // Unbroken control run on boot_playable("orb rush") + "scene": "current" MUST PASS before mutating it!
    session.call("boot_playable", json!({ "goal": "orb rush" })).unwrap();
    let control_current = session
        .call(
            "playtest_run",
            json!({
                "scene": "current",
                "ticks": 180,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [
                    { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
                    { "kind": "event_fired", "event": "goal_reached", "expected": true },
                    { "kind": "outcome", "expected": "won" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(
        control_current["passed"],
        json!(true),
        "unbroken control run on boot_playable('orb rush') + current scene MUST pass: {}",
        control_current["assertions"]
    );
    assert_eq!(control_current["outcome"], json!("won"));

    // Broken #1: remove goal_orb from the exact same loaded scene -> must FAIL
    let goal_eid = session
        .unified_bridge()
        .scene
        .entities
        .values()
        .find(|e| e.name.eq_ignore_ascii_case("goal_orb"))
        .map(|e| e.id.0)
        .expect("goal_orb in agent_demo");
    session
        .call("native_scene_graph", json!({ "action": "delete", "id": goal_eid }))
        .unwrap();
    let broken_no_goal = session
        .call(
            "playtest_run",
            json!({
                "scene": "current",
                "ticks": 180,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [
                    { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
                    { "kind": "event_fired", "event": "goal_reached", "expected": true },
                    { "kind": "outcome", "expected": "won" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(broken_no_goal["passed"], json!(false));
    assert_eq!(broken_no_goal["outcome"], json!("playing"));

    // Broken #2: restore scene and block path with solid wall -> player collides & FAILS
    session.call("boot_playable", json!({ "goal": "orb rush" })).unwrap();
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "blocker_wall",
                "pos": [0.0, 0.5, 2.0],
                "scale": [6.0, 3.0, 1.0],
                "tags": ["wall", "solid"]
            }),
        )
        .unwrap();
    let broken_blocked = session
        .call(
            "playtest_run",
            json!({
                "scene": "current",
                "ticks": 180,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [
                    { "kind": "event_fired", "event": "goal_reached", "expected": true },
                    { "kind": "outcome", "expected": "won" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(broken_blocked["passed"], json!(false));
    assert_eq!(broken_blocked["outcome"], json!("playing"));
    assert!(broken_blocked["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == json!("collision") && e["entity"] == json!("blocker_wall")));
}

#[test]
fn playtest_replay_matches_and_detects_first_diverging_tick() {
    let out = TestOutGuard::new("playtest_replay");
    let mut session = open_gpu_session(160, 90);

    let rec_rel = out.rel("rec.json");
    let run = session
        .call(
            "playtest_run",
            json!({
                "scene": "public/scenes/agent_demo.json",
                "ticks": 180,
                "dt": 1.0 / 60.0,
                "seed": 11,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [{ "kind": "outcome", "expected": "won" }],
                "record_path": rec_rel
            }),
        )
        .unwrap();
    assert_eq!(run["passed"], json!(true));

    // Exact match replay
    let ok_rep = session
        .call("playtest_replay", json!({ "recording_path": rec_rel }))
        .unwrap();
    assert_eq!(ok_rep["matched"], json!(true));
    assert!(ok_rep["diverged_tick"].is_null());
    assert_eq!(ok_rep["ticks_verified"], json!(180));

    // Tamper tick 15 hash -> reports diverged_tick == 15
    let mut tampered = run["recording"].clone();
    tampered["tick_hashes"][15] = json!("0".repeat(64));
    let div_rep = session
        .call("playtest_replay", json!({ "recording": tampered }))
        .unwrap();
    assert_eq!(div_rep["matched"], json!(false));
    assert_eq!(div_rep["diverged_tick"], json!(15));
}

#[test]
fn adversarial_errors_reject_malformed_huge_missing_and_path_escapes() {
    let mut session = open_gpu_session(160, 90);

    let cases: Vec<(&str, Value, &str)> = vec![
        ("capture_frame", json!({ "width": 0, "height": 180 }), "width"),
        ("capture_frame", json!({ "width": 99999, "height": 180 }), "width"),
        ("capture_frame", json!({ "bogus_field": 1 }), "bogus_field"),
        ("capture_frame", json!({ "camera": "nonexistent_cam" }), "camera"),
        ("capture_frame", json!({ "path": "../outside_project.png" }), "path"),
        ("capture_frame", json!({ "path": "C:\\Windows\\Temp\\outside.png" }), "path"),
        ("capture_frame", json!({ "path": "Cargo.toml" }), "evidence/agent/eyes"),
        ("capture_frame", json!({ "path": "crates/aether-host/src/lib.rs" }), "evidence/agent/eyes"),
        ("capture_frame", json!({ "path": ".git/HEAD" }), "evidence/agent/eyes"),
        ("capture_frame", json!({ "path": "target/escape.png" }), "evidence/agent/eyes"),
        ("capture_frame", json!({ "path": "evidence/agent/eyes/evil.rs" }), ".png"),
        ("capture_frame", json!({ "path": "evidence/agent/eyes/evil.txt" }), ".png"),
        ("capture_frame", json!({ "path": "evidence/agent/eyes/evil.json" }), ".png"),
        ("capture_buffers", json!({ "out_dir": "../../escape_dir" }), "out_dir"),
        ("capture_buffers", json!({ "out_dir": "crates/aether-host/src" }), "evidence/agent/eyes"),
        ("capture_buffers", json!({ "out_dir": "target/escape_bufs" }), "evidence/agent/eyes"),
        ("capture_buffers", json!({ "width": 2049, "height": 180 }), "width"),
        ("query_screen", json!({ "width": 180, "height": 2049 }), "height"),
        ("pick", json!({ "x": 10, "y": 10, "width": 2049, "height": 180 }), "width"),
        ("pick", json!({ "x": 9999, "y": 10 }), "x"),
        ("pick", json!({ "x": -5, "y": 10 }), "x"),
        ("compare_image", json!({ "captured_path": "missing_a.png", "reference_path": "missing_b.png" }), "captured_path"),
        ("compare_image", json!({ "captured_path": "../evil.png", "reference_path": "public/scenes/agent_demo.json" }), "captured_path"),
        ("compare_image", json!({ "captured_path": "public/scenes/agent_demo.json", "reference_path": "public/scenes/agent_demo.json", "heatmap_path": "Cargo.toml" }), "evidence/agent/eyes"),
        ("compare_image", json!({ "captured_path": "public/scenes/agent_demo.json", "reference_path": "public/scenes/agent_demo.json", "heatmap_path": "evidence/agent/eyes/bad.txt" }), ".png"),
        ("playtest_run", json!({ "scene": "does_not_exist_scene", "ticks": 10, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "scene"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 0, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "ticks"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 9999999, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "ticks"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "../escape_rec.json", "assertions": [{"kind": "outcome", "expected": "playing"}] }), "record_path"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "assertions": [] }), "assertions"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "Cargo.toml", "assertions": [{"kind": "outcome", "expected": "playing"}] }), "evidence/agent/eyes"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "crates/aether-host/src/lib.rs", "assertions": [{"kind": "outcome", "expected": "playing"}] }), "evidence/agent/eyes"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "evidence/agent/eyes/bad.png", "assertions": [{"kind": "outcome", "expected": "playing"}] }), ".json"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "evidence/agent/eyes/bad.txt", "assertions": [{"kind": "outcome", "expected": "playing"}] }), ".json"),
        ("playtest_replay", json!({}), "recording"),
        ("playtest_replay", json!({ "recording_path": "../escape_rec.json" }), "recording_path"),
    ];

    for (tool, args, expected_substr) in cases {
        let err = session
            .call(tool, args.clone())
            .expect_err(&format!("{tool} with {args} MUST fail"));
        assert!(
            err.to_ascii_lowercase().contains(&expected_substr.to_ascii_lowercase()),
            "{tool} error '{err}' should mention '{expected_substr}'"
        );
        assert!(
            err.contains("Example:"),
            "{tool} error '{err}' must include an actionable Example"
        );
    }

    // Confirm no file was created outside project root
    assert!(!Path::new("C:\\Windows\\Temp\\outside.png").exists());
}

#[test]
fn find_project_root_fails_when_no_workspace_markers_exist() {
    let temp_dir = std::env::temp_dir();
    let err_cwd = aether_host::agent_eyes::find_project_root(None, &temp_dir)
        .expect_err("temp dir without Cargo.toml/.git must fail project root discovery");
    assert!(
        err_cwd.contains("Cargo.toml") || err_cwd.contains("project root"),
        "unexpected error: {err_cwd}"
    );

    let err_env = aether_host::agent_eyes::find_project_root(
        Some("C:\\nonexistent_aether_root_xyz_999999"),
        &temp_dir,
    )
    .expect_err("nonexistent AETHER_PROJECT_ROOT must fail");
    assert!(
        err_env.contains("AETHER_PROJECT_ROOT"),
        "unexpected error: {err_env}"
    );
}
