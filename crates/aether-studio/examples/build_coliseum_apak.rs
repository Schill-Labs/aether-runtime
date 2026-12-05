//! Standalone builder for the **Coliseum Synthetic Test Rig Animation Slice** `.aether` scene and `.apak` archive.
//!
//! Run with:
//! ```text
//! cargo run -p aether-studio --example build_coliseum_apak
//! ```
//!
//! Writes:
//! - `scenes/coliseum_anim.aether`
//! - `scenes/coliseum_anim.apak` (containing `scene.aether` and `manifest.json`)

use aether_core::grasp_affordance::builtin_held_item_affordance;
use aether_core::smart_anim::{FlatGroundQuery, SmartAnimController, SmartAnimInput};
use aether_core::world_doc::{
    CameraDef, LightDef, LightKind, MaterialGraphDef, MaterialId, MaterialShaderModel, MeshRef,
    PhysicsComponentRef, SkeletonPoseRef, SmartAnimComponent, Transform, UnifiedScene,
};
use aether_render::ApakWriter;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

fn sanitize_mat4_cols(m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    for col in &m {
        for &v in col {
            if !v.is_finite() {
                return Mat4::IDENTITY.to_cols_array_2d();
            }
        }
    }
    m
}

fn add_pbr_material(
    scene: &mut UnifiedScene,
    name: &str,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
) -> MaterialId {
    scene.insert_material(MaterialGraphDef {
        id: MaterialId(0),
        name: name.to_string(),
        preset: name.to_string(),
        shader_model: MaterialShaderModel::StandardPbr,
        base_color,
        metallic: sanitize_f32(metallic, 0.0).clamp(0.0, 1.0),
        roughness: sanitize_f32(roughness, 0.5).clamp(0.04, 1.0),
        ..Default::default()
    })
}

fn mesh_ref(asset_path: &str) -> MeshRef {
    MeshRef {
        asset_path: asset_path.to_string(),
        ..Default::default()
    }
}

fn static_box_collider(half_extents: [f32; 3], friction: f32) -> PhysicsComponentRef {
    PhysicsComponentRef {
        body_type: "Static".to_string(),
        collider_shape: "Box".to_string(),
        half_extents,
        radius: half_extents[0].max(half_extents[1]).max(half_extents[2]),
        mass: 0.0,
        restitution: 0.12,
        friction: sanitize_f32(friction, 0.78).clamp(0.0, 1.0),
        is_trigger: false,
    }
}

fn look_rotation_neg_z(eye: Vec3, target: Vec3, up: Vec3) -> Quat {
    let view = glam::camera::rh::view::look_at_mat4(eye, target, up);
    let inv = view.inverse();
    let (_, rot, _) = inv.to_scale_rotation_translation();
    if rot.is_finite() && rot.length_squared() > 1.0e-8 {
        rot.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn initial_coliseum_pose(
    world_pos: [f32; 3],
) -> (SkeletonPoseRef, Option<Vec3>, Option<Quat>) {
    let mut ctrl = SmartAnimController::from_preset("synthetic_coliseum_rig");
    let mut cfg = ctrl.config().clone();
    cfg.held_item = Some("rifle".to_string());
    ctrl.apply_config(cfg);

    let input = SmartAnimInput {
        world_pos: Vec3::from_array(world_pos),
        grounded: true,
        held_object: builtin_held_item_affordance("rifle"),
        ..Default::default()
    };
    let out = ctrl.step(&input, &FlatGroundQuery { ground_y: 0.0 }, 1.0 / 60.0);

    let bone_matrices = out
        .gpu_pose
        .bone_matrices
        .iter()
        .copied()
        .map(sanitize_mat4_cols)
        .collect();
    let mut morph_weights = [0.0f32; 52];
    for (i, &w) in out.gpu_pose.morph_weights.iter().take(52).enumerate() {
        morph_weights[i] = sanitize_f32(w, 0.0).clamp(0.0, 1.0);
    }

    let pose = SkeletonPoseRef {
        skeleton_asset: "synthetic_coliseum_rig".to_string(),
        asset_id: None,
        bone_matrices,
        morph_weights,
        active_clip: Some(out.telemetry.active_clip),
        clip_time: sanitize_f32(out.telemetry.clip_time_s, 0.0).max(0.0),
    };
    (pose, out.held_item_world_pos, out.held_item_world_rot)
}

fn build_coliseum_scene() -> UnifiedScene {
    let mut scene = UnifiedScene::new("ColiseumAnimSlice");

    // ------------------------------------------------------------------------
    // PBR Materials
    // ------------------------------------------------------------------------
    let mat_sand_light = add_pbr_material(
        &mut scene,
        "ColiseumSandLight",
        [0.66, 0.60, 0.50, 1.0],
        0.02,
        0.84,
    );
    let mat_stone_warm = add_pbr_material(
        &mut scene,
        "ColiseumStoneWarm",
        [0.50, 0.45, 0.37, 1.0],
        0.03,
        0.86,
    );
    let mat_pillar = add_pbr_material(
        &mut scene,
        "ColiseumSandstonePillar",
        [0.64, 0.57, 0.46, 1.0],
        0.04,
        0.78,
    );
    let mat_hero = add_pbr_material(
        &mut scene,
        "ColiseumHeroArmor",
        [0.24, 0.30, 0.38, 1.0],
        0.22,
        0.48,
    );
    let mat_gunmetal = add_pbr_material(
        &mut scene,
        "DarkGunmetal",
        [0.14, 0.15, 0.17, 1.0],
        0.82,
        0.32,
    );

    // ------------------------------------------------------------------------
    // 1. Alternating 1m x 1m Sandstone Checkerboard Floor (-8..8 X, -4..22 Z)
    //    y = -0.05, thickness = 0.10 => top surface at y = 0.000
    // ------------------------------------------------------------------------
    for z_idx in -4..22i32 {
        for x_idx in -8..8i32 {
            let is_light = (x_idx + z_idx).rem_euclid(2) == 0;
            let tile_id = scene.spawn(format!("FloorTile_{x_idx}_{z_idx}"));
            if let Some(ent) = scene.get_mut(tile_id) {
                ent.transform = Transform::from_trs(
                    Vec3::new(x_idx as f32 + 0.5, -0.05, z_idx as f32 + 0.5),
                    Quat::IDENTITY,
                    Vec3::new(1.0, 0.10, 1.0),
                );
                ent.mesh = Some(mesh_ref("primitive:cube"));
                ent.material = Some(if is_light {
                    mat_sand_light
                } else {
                    mat_stone_warm
                });
                ent.tags.insert("ground".to_string());
            }
        }
    }

    // Single floor collider spanning the arena footprint
    let floor_col_id = scene.spawn("ColiseumFloorCollider");
    if let Some(ent) = scene.get_mut(floor_col_id) {
        ent.transform = Transform::from_trs(
            Vec3::new(0.0, -0.05, 9.0),
            Quat::IDENTITY,
            Vec3::new(16.0, 0.10, 26.0),
        );
        ent.physics = Some(static_box_collider([8.0, 0.05, 13.0], 0.85));
        ent.visible = false;
        ent.tags.insert("ground".to_string());
    }

    // ------------------------------------------------------------------------
    // 2. 8 Perimeter Coliseum Sandstone Pillars
    // ------------------------------------------------------------------------
    let pillar_coords: [(f32, f32); 8] = [
        (-6.5, -2.0),
        (6.5, -2.0),
        (-6.5, 5.0),
        (6.5, 5.0),
        (-6.5, 12.0),
        (6.5, 12.0),
        (-6.5, 19.0),
        (6.5, 19.0),
    ];
    for (idx, (px, pz)) in pillar_coords.iter().copied().enumerate() {
        let pid = scene.spawn(format!("ColiseumPillar_{idx}"));
        if let Some(ent) = scene.get_mut(pid) {
            ent.transform = Transform::from_trs(
                Vec3::new(px, 2.75, pz),
                Quat::IDENTITY,
                Vec3::new(0.95, 5.5, 0.95),
            );
            ent.mesh = Some(mesh_ref("primitive:cube"));
            ent.material = Some(mat_pillar);
            ent.physics = Some(static_box_collider([0.475, 2.75, 0.475], 0.75));
            ent.tags.insert("pillar".to_string());
        }
    }

    // ------------------------------------------------------------------------
    // 3. 3-Point Sunlit Arena Lighting (Sun Key + Warm Bounce + Cool Rim)
    // ------------------------------------------------------------------------
    let sun_id = scene.spawn("ColiseumSunKey");
    if let Some(ent) = scene.get_mut(sun_id) {
        let sun_rot = Quat::from_euler(
            EulerRot::YXZ,
            34.0_f32.to_radians(),
            -46.0_f32.to_radians(),
            0.0,
        );
        ent.transform = Transform::from_trs(Vec3::new(8.0, 14.0, -6.0), sun_rot, Vec3::ONE);
        ent.light = Some(LightDef {
            kind: LightKind::Directional,
            color: [1.0, 0.95, 0.86],
            intensity: 3.6,
            radius: 60.0,
            cast_shadows: true,
            temperature_kelvin: 5600.0,
            ..Default::default()
        });
        ent.tags.insert("light".to_string());
    }

    let bounce_id = scene.spawn("ColiseumWarmBounce");
    if let Some(ent) = scene.get_mut(bounce_id) {
        ent.transform = Transform::from_trs(Vec3::new(-7.0, 4.5, 6.0), Quat::IDENTITY, Vec3::ONE);
        ent.light = Some(LightDef {
            kind: LightKind::Point,
            color: [1.0, 0.84, 0.62],
            intensity: 12.0,
            radius: 28.0,
            cast_shadows: false,
            temperature_kelvin: 3600.0,
            ..Default::default()
        });
        ent.tags.insert("light".to_string());
    }

    let rim_id = scene.spawn("ColiseumCoolRim");
    if let Some(ent) = scene.get_mut(rim_id) {
        let rim_rot = Quat::from_euler(
            EulerRot::YXZ,
            -148.0_f32.to_radians(),
            -30.0_f32.to_radians(),
            0.0,
        );
        ent.transform = Transform::from_trs(Vec3::new(6.5, 5.5, 14.0), rim_rot, Vec3::ONE);
        ent.light = Some(LightDef {
            kind: LightKind::Spot,
            color: [0.70, 0.84, 1.0],
            intensity: 16.0,
            radius: 26.0,
            inner_cone_deg: 24.0,
            outer_cone_deg: 52.0,
            cast_shadows: false,
            temperature_kelvin: 8400.0,
            ..Default::default()
        });
        ent.tags.insert("light".to_string());
    }

    // ------------------------------------------------------------------------
    // 4. SyntheticColiseumHero (52-bone Mixamo-convention SmartAnimController + SkeletonPoseRef)
    // ------------------------------------------------------------------------
    let hero_pos = [0.0, 0.0, 0.0];
    let (hero_pose, held_pos, held_rot) = initial_coliseum_pose(hero_pos);
    let hero_id = scene.spawn("SyntheticColiseumHero");
    if let Some(ent) = scene.get_mut(hero_id) {
        ent.transform = Transform::from_trs(Vec3::from_array(hero_pos), Quat::IDENTITY, Vec3::ONE);
        ent.mesh = Some(mesh_ref("primitive:skinned_synthetic_coliseum_rig"));
        ent.material = Some(mat_hero);
        ent.smart_anim = Some(SmartAnimComponent {
            enabled: true,
            preset: "synthetic_coliseum_rig".to_string(),
            archetype: "humanoid".to_string(),
            held_item: Some("rifle".to_string()),
            ..Default::default()
        });
        ent.skeleton_pose = Some(hero_pose);
        ent.tags.insert("player".to_string());
    }

    // ------------------------------------------------------------------------
    // 5. ColiseumRifle (held_by:SyntheticColiseumHero)
    // ------------------------------------------------------------------------
    let rifle_id = scene.spawn("ColiseumRifle");
    if let Some(ent) = scene.get_mut(rifle_id) {
        let pos = held_pos
            .filter(|v| v.is_finite())
            .unwrap_or(Vec3::new(0.18, 1.12, 0.28));
        let rot = held_rot
            .filter(|q| q.is_finite() && q.length_squared() > 1.0e-8)
            .map(|q| q.normalize())
            .unwrap_or(Quat::IDENTITY);
        ent.transform = Transform::from_trs(pos, rot, Vec3::new(0.06, 0.10, 0.72));
        ent.mesh = Some(mesh_ref("primitive:cube"));
        ent.material = Some(mat_gunmetal);
        ent.tags.insert("held_by:SyntheticColiseumHero".to_string());
    }

    // ------------------------------------------------------------------------
    // 6. MainCamera at [2.35, 1.35, 2.75] looking at [0.0, 0.98, 0.0], fovy=45
    // ------------------------------------------------------------------------
    let cam_eye = Vec3::new(2.35, 1.35, 2.75);
    let cam_target = Vec3::new(0.0, 0.98, 0.0);
    let cam_id = scene.spawn("MainCamera");
    if let Some(ent) = scene.get_mut(cam_id) {
        ent.transform = Transform::from_trs(
            cam_eye,
            look_rotation_neg_z(cam_eye, cam_target, Vec3::Y),
            Vec3::ONE,
        );
        ent.camera = Some(CameraDef {
            fov_deg: 45.0,
            znear: 0.1,
            zfar: 500.0,
            is_primary: true,
            ..Default::default()
        });
        ent.tags.insert("camera".to_string());
    }
    scene.active_camera = Some(cam_id);

    scene.propagate_transforms();
    scene
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scene = build_coliseum_scene();
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let scenes_dir = workspace_root.join("scenes");
    fs::create_dir_all(&scenes_dir)?;

    let scene_path = scenes_dir.join("coliseum_anim.aether");
    let pak_path = scenes_dir.join("coliseum_anim.apak");

    let scene_text = scene.to_aether_text();
    fs::write(&scene_path, &scene_text)?;

    let manifest = serde_json::to_vec_pretty(&json!({
        "title": "ColiseumAnimSlice",
        "version": "0.1.0",
        "character_preset": "synthetic_coliseum_rig",
        "asset_source": "synthetic_blender_script_mannequin"
    }))?;

    let mut writer = ApakWriter::new();
    writer.add_entry("scene.aether", scene_text.as_bytes());
    writer.add_entry("manifest.json", &manifest);
    writer.write_to_file(&pak_path)?;

    let scene_display = fs::canonicalize(&scene_path).unwrap_or(scene_path);
    let pak_display = fs::canonicalize(&pak_path).unwrap_or(pak_path);
    println!(
        "COLISEUM_APAK_OK scene={} pak={} entities={}",
        scene_display.display(),
        pak_display.display(),
        scene.len()
    );
    Ok(())
}
