"""Import Synthetic Coliseum 52-bone test rig FBX assets (Mixamo 52-bone convention), build matched 480-frame LevelSequence & MRQ preset in UE 5.8."""
from __future__ import annotations

import json
import math
import os
from pathlib import Path
import time
import unreal

REPO_ROOT = Path(__file__).resolve().parent.parent
ASSETS_DIR = Path(
    os.environ.get(
        "COLISEUM_ASSETS_DIR",
        str(REPO_ROOT / "assets" / "synthetic_coliseum_rig"),
    )
).resolve()
FRAMES_DIR = Path(
    os.environ.get(
        "COLISEUM_FRAMES_DIR",
        str(REPO_ROOT / "evidence" / "animation" / "2026-12-04-coliseum-synthetic-rig" / "ue_frames"),
    )
).resolve()
BASE_YAW_DEG = float(os.environ.get("COLISEUM_BASE_YAW_DEG", "0.0"))
YAW_SIGN = float(os.environ.get("COLISEUM_YAW_SIGN", "-1.0"))

PROJECT_DIR = Path(unreal.Paths.project_dir()).resolve()
CHOREO_PATH = ASSETS_DIR / "synthetic_coliseum_choreography.json"

CLIP_FILES = [
    "Idle",
    "Walk",
    "Run",
    "Strafe_Left",
    "Strafe_Right",
    "Turn_Left_90",
    "Turn_Right_90",
    "Jump_Air",
    "Land_Recover",
    "Rifle_Aim_Idle",
    "Hit_Reaction",
]

CONTENT_ROOT = "/Game/Coliseum"
ANIMS_FOLDER = f"{CONTENT_ROOT}/Anims"
MAP_PATH = f"{CONTENT_ROOT}/ColiseumAnimMap"

asset_tools = unreal.AssetToolsHelpers.get_asset_tools()
asset_lib = unreal.EditorAssetLibrary
actor_sub = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
level_sub = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)


def finite_float(val: float, default: float = 0.0) -> float:
    f = float(val)
    return f if math.isfinite(f) else default


def vec_ue(v) -> unreal.Vector:
    """Map Aether Y-up meters (x, y_up, z_fwd) -> UE 5.8 Z-up cm (100*x, 100*z, 100*y)."""
    x = finite_float(v[0])
    y = finite_float(v[1])
    z = finite_float(v[2])
    return unreal.Vector(100.0 * x, 100.0 * z, 100.0 * y)


def unwrap_deg(prev_deg: float, cur_deg: float) -> float:
    diff = (cur_deg - prev_deg + 180.0) % 360.0 - 180.0
    return prev_deg + diff


def create_simple_material(name: str, rgb: tuple[float, float, float], roughness: float = 0.82) -> unreal.Material:
    mat_path = f"{CONTENT_ROOT}/{name}"
    if asset_lib.does_asset_exist(mat_path):
        asset_lib.delete_asset(mat_path)
    mat = asset_tools.create_asset(name, CONTENT_ROOT, unreal.Material, unreal.MaterialFactoryNew())
    assert mat is not None, f"Failed to create material {name}"

    mel = unreal.MaterialEditingLibrary
    color_node = mel.create_material_expression(mat, unreal.MaterialExpressionConstant3Vector, -300, -100)
    color_node.set_editor_property("constant", unreal.LinearColor(rgb[0], rgb[1], rgb[2], 1.0))
    mel.connect_material_property(color_node, "", unreal.MaterialProperty.MP_BASE_COLOR)

    rough_node = mel.create_material_expression(mat, unreal.MaterialExpressionConstant, -300, 120)
    rough_node.set_editor_property("r", float(roughness))
    mel.connect_material_property(rough_node, "", unreal.MaterialProperty.MP_ROUGHNESS)

    mel.recompile_material(mat)
    assert asset_lib.save_loaded_asset(mat)
    return mat


def import_hero_skeletal_mesh() -> tuple[unreal.SkeletalMesh, unreal.Skeleton]:
    fbx_path = str(ASSETS_DIR / "Synthetic_Coliseum_Rig.fbx")
    assert Path(fbx_path).is_file(), f"Missing {fbx_path}"

    task = unreal.AssetImportTask()
    task.set_editor_property("filename", fbx_path)
    task.set_editor_property("destination_path", CONTENT_ROOT)
    task.set_editor_property("destination_name", "Synthetic_Coliseum_Rig")
    task.set_editor_property("automated", True)
    task.set_editor_property("replace_existing", True)
    task.set_editor_property("save", True)

    opts = unreal.FbxImportUI()
    opts.set_editor_property("import_mesh", True)
    opts.set_editor_property("import_as_skeletal", True)
    opts.set_editor_property("import_animations", False)
    opts.set_editor_property("import_materials", True)
    opts.set_editor_property("import_textures", True)
    opts.set_editor_property("create_physics_asset", False)
    opts.set_editor_property("mesh_type_to_import", unreal.FBXImportType.FBXIT_SKELETAL_MESH)
    sk_data = opts.get_editor_property("skeletal_mesh_import_data")
    sk_data.set_editor_property("convert_scene", True)
    sk_data.set_editor_property("force_front_x_axis", False)
    sk_data.set_editor_property("import_uniform_scale", 1.0)
    task.set_editor_property("options", opts)

    asset_tools.import_asset_tasks([task])

    skel_mesh = None
    skeleton = None
    for obj in task.get_objects():
        if isinstance(obj, unreal.SkeletalMesh):
            skel_mesh = obj
        elif isinstance(obj, unreal.Skeleton):
            skeleton = obj

    if skel_mesh is None:
        skel_mesh = unreal.load_asset(f"{CONTENT_ROOT}/Synthetic_Coliseum_Rig")
    assert isinstance(skel_mesh, unreal.SkeletalMesh), "Failed to import Synthetic_Coliseum_Rig SkeletalMesh"

    if skeleton is None:
        skeleton = skel_mesh.get_editor_property("skeleton")
    assert isinstance(skeleton, unreal.Skeleton), "Failed to locate Synthetic_Coliseum_Rig Skeleton"

    asset_lib.save_loaded_asset(skel_mesh)
    asset_lib.save_loaded_asset(skeleton)
    return skel_mesh, skeleton


def import_rifle_static_mesh() -> unreal.StaticMesh:
    fbx_path = str(ASSETS_DIR / "Synthetic_Coliseum_Rifle.fbx")
    assert Path(fbx_path).is_file(), f"Missing {fbx_path}"

    task = unreal.AssetImportTask()
    task.set_editor_property("filename", fbx_path)
    task.set_editor_property("destination_path", CONTENT_ROOT)
    task.set_editor_property("destination_name", "Synthetic_Coliseum_Rifle")
    task.set_editor_property("automated", True)
    task.set_editor_property("replace_existing", True)
    task.set_editor_property("save", True)

    opts = unreal.FbxImportUI()
    opts.set_editor_property("import_mesh", True)
    opts.set_editor_property("import_as_skeletal", False)
    opts.set_editor_property("import_animations", False)
    opts.set_editor_property("import_materials", True)
    opts.set_editor_property("import_textures", True)
    opts.set_editor_property("mesh_type_to_import", unreal.FBXImportType.FBXIT_STATIC_MESH)
    sm_data = opts.get_editor_property("static_mesh_import_data")
    sm_data.set_editor_property("convert_scene", True)
    sm_data.set_editor_property("combine_meshes", True)
    sm_data.set_editor_property("import_uniform_scale", 1.0)
    task.set_editor_property("options", opts)

    asset_tools.import_asset_tasks([task])

    rifle_mesh = None
    for obj in task.get_objects():
        if isinstance(obj, unreal.StaticMesh):
            rifle_mesh = obj
    if rifle_mesh is None:
        rifle_mesh = unreal.load_asset(f"{CONTENT_ROOT}/Synthetic_Coliseum_Rifle")
    assert isinstance(rifle_mesh, unreal.StaticMesh), "Failed to import Synthetic_Coliseum_Rifle StaticMesh"
    asset_lib.save_loaded_asset(rifle_mesh)
    return rifle_mesh


def import_all_animations(skeleton: unreal.Skeleton) -> dict[str, unreal.AnimSequence]:
    anims: dict[str, unreal.AnimSequence] = {}
    for clip_name in CLIP_FILES:
        fbx_path = str(ASSETS_DIR / f"{clip_name}.fbx")
        assert Path(fbx_path).is_file(), f"Missing {fbx_path}"

        existing_path = f"{ANIMS_FOLDER}/{clip_name}"
        if asset_lib.does_asset_exist(existing_path):
            asset_lib.delete_asset(existing_path)

        task = unreal.AssetImportTask()
        task.set_editor_property("filename", fbx_path)
        task.set_editor_property("destination_path", ANIMS_FOLDER)
        task.set_editor_property("destination_name", clip_name)
        task.set_editor_property("automated", True)
        task.set_editor_property("replace_existing", True)
        task.set_editor_property("save", True)

        opts = unreal.FbxImportUI()
        opts.set_editor_property("import_mesh", False)
        opts.set_editor_property("import_as_skeletal", True)
        opts.set_editor_property("import_animations", True)
        opts.set_editor_property("import_materials", False)
        opts.set_editor_property("import_textures", False)
        opts.set_editor_property("skeleton", skeleton)
        opts.set_editor_property("mesh_type_to_import", unreal.FBXImportType.FBXIT_ANIMATION)
        anim_data = opts.get_editor_property("anim_sequence_import_data")
        anim_data.set_editor_property("convert_scene", True)
        anim_data.set_editor_property("convert_scene_unit", True)
        anim_data.set_editor_property("import_uniform_scale", 100.0)
        anim_data.set_editor_property("animation_length", unreal.FBXAnimationLengthImportType.FBXALIT_EXPORTED_TIME)
        anim_data.set_editor_property("import_bone_tracks", True)
        anim_data.set_editor_property("remove_redundant_keys", False)
        task.set_editor_property("options", opts)

        asset_tools.import_asset_tasks([task])

        anim_seq = None
        for obj in task.get_objects():
            if isinstance(obj, unreal.AnimSequence):
                anim_seq = obj
                break
        if anim_seq is None:
            for candidate in [
                f"{ANIMS_FOLDER}/{clip_name}",
                f"{ANIMS_FOLDER}/{clip_name}_Anim",
            ]:
                if asset_lib.does_asset_exist(candidate):
                    loaded = unreal.load_asset(candidate)
                    if isinstance(loaded, unreal.AnimSequence):
                        anim_seq = loaded
                        break
        assert isinstance(anim_seq, unreal.AnimSequence), f"Failed to import AnimSequence for {clip_name}"
        asset_lib.save_loaded_asset(anim_seq)
        anims[clip_name] = anim_seq
    return anims


def new_asset(label: str, cls, factory):
    path = f"{CONTENT_ROOT}/{label}"
    if asset_lib.does_asset_exist(path):
        assert asset_lib.delete_asset(path)
    obj = asset_tools.create_asset(label, CONTENT_ROOT, cls, factory)
    assert obj is not None, f"Failed to create asset {label}"
    return obj


def spawn(cls, label: str, location=unreal.Vector(), rotation=unreal.Rotator()):
    actor = actor_sub.spawn_actor_from_class(cls, location, rotation)
    assert actor is not None, f"Failed to spawn {label}"
    actor.set_actor_label(f"Coliseum_{label}")
    return actor


def spawn_checkerboard_floor():
    """Spawn a 1m x 1m sandstone checkerboard floor with top surface at exactly z = 0.0."""
    cube_mesh = unreal.load_asset("/Engine/BasicShapes/Cube")
    assert cube_mesh is not None, "Missing /Engine/BasicShapes/Cube"

    mat_light = create_simple_material("M_ColiseumSandLight", (0.64, 0.56, 0.44), roughness=0.84)
    mat_dark = create_simple_material("M_ColiseumSandDark", (0.45, 0.38, 0.29), roughness=0.86)

    # BasicShapes/Cube is 100x100x100 cm centered at origin.
    # Scale Z = 0.04 (4 cm thick), center Z = -2.0 cm -> top face is at exactly z = 0.0 cm.
    scale = unreal.Vector(1.0, 1.0, 0.04)
    rot = unreal.Rotator(0.0, 0.0, 0.0)
    for ix in range(-10, 11):
        for iy in range(-6, 26):
            loc = unreal.Vector(ix * 100.0 + 50.0, iy * 100.0 + 50.0, -2.0)
            tile = spawn(unreal.StaticMeshActor, f"Floor_{ix}_{iy}", loc, rot)
            tile.set_actor_scale3d(scale)
            smc = tile.static_mesh_component
            smc.set_static_mesh(cube_mesh)
            smc.set_material(0, mat_light if (ix + iy) % 2 == 0 else mat_dark)
            smc.set_mobility(unreal.ComponentMobility.STATIC)
            smc.set_editor_property("cast_shadow", False)

    # Large sandstone horizon skirt below the checkerboard so there is no black void at the horizon.
    plane_mesh = unreal.load_asset("/Engine/BasicShapes/Plane")
    if plane_mesh is not None:
        skirt = spawn(unreal.StaticMeshActor, "HorizonSkirt", unreal.Vector(0.0, 800.0, -4.5), rot)
        skirt.set_actor_scale3d(unreal.Vector(500.0, 500.0, 1.0))
        ssmc = skirt.static_mesh_component
        ssmc.set_static_mesh(plane_mesh)
        ssmc.set_material(0, mat_dark)
        ssmc.set_mobility(unreal.ComponentMobility.STATIC)
        ssmc.set_editor_property("cast_shadow", False)


def add_key_linear(channel, frame_num: int, value: float):
    fn = unreal.FrameNumber(int(frame_num))
    channel.add_key(
        time=fn,
        new_value=finite_float(value),
        interpolation=unreal.MovieSceneKeyInterpolation.LINEAR,
    )


def main():
    t0 = time.perf_counter()
    choreo = json.loads(CHOREO_PATH.read_text(encoding="utf-8"))
    fps = int(round(float(choreo["fps"])))
    total_frames = int(choreo["total_frames"])
    segments = choreo["segments"]
    frames = choreo["frames"]
    assert len(frames) == total_frames, f"Expected {total_frames} frames, got {len(frames)}"

    # 1. Import Hero SkeletalMesh, Rifle StaticMesh, and all 11 AnimSequences.
    hero_mesh, hero_skeleton = import_hero_skeletal_mesh()
    rifle_mesh = import_rifle_static_mesh()
    anims = import_all_animations(hero_skeleton)

    # Verify Idle root bone scale/height matches cm-scale skeleton (~93 cm hips height).
    hips_pose0 = unreal.AnimationLibrary.get_bone_pose_for_frame(anims["Idle"], "Hips", 0, False)
    unreal.log(
        f"COLISEUM_IDLE_HIPS_F0 pos=({hips_pose0.translation.x:.2f},{hips_pose0.translation.y:.2f},{hips_pose0.translation.z:.2f}) "
        f"scale=({hips_pose0.scale3d.x:.2f},{hips_pose0.scale3d.y:.2f},{hips_pose0.scale3d.z:.2f})"
    )
    assert 50.0 < hips_pose0.translation.z < 140.0, f"Unexpected Hips Z height: {hips_pose0.translation.z}"

    bounds = hero_mesh.get_imported_bounds()
    unreal.log(
        f"COLISEUM_HERO_BOUNDS origin=({bounds.origin.x:.1f},{bounds.origin.y:.1f},{bounds.origin.z:.1f}) "
        f"extent=({bounds.box_extent.x:.1f},{bounds.box_extent.y:.1f},{bounds.box_extent.z:.1f})"
    )

    # 2. Load existing map (clearing Coliseum_ actors) or create a fresh map.
    if asset_lib.does_asset_exist(MAP_PATH):
        assert level_sub.load_level(MAP_PATH)
        for item in actor_sub.get_all_level_actors():
            if item.get_actor_label().startswith("Coliseum_"):
                actor_sub.destroy_actor(item)
    else:
        assert level_sub.new_level(MAP_PATH)

    # 3. Environment: SkyAtmosphere, Sun DirectionalLight, SkyLight, Sandstone Checkerboard Floor.
    spawn(unreal.SkyAtmosphere, "SkyAtmosphere")

    sun_actor = spawn(unreal.DirectionalLight, "Sun", unreal.Vector(0.0, 0.0, 500.0), unreal.Rotator(-48.0, -125.0, 0.0))
    sun = sun_actor.get_component_by_class(unreal.DirectionalLightComponent)
    sun.set_mobility(unreal.ComponentMobility.MOVABLE)
    sun.set_intensity(4.5)
    sun.set_light_color(unreal.LinearColor(1.0, 0.96, 0.90, 1.0))
    sun.set_editor_property("cast_shadows", True)
    sun.set_editor_property("atmosphere_sun_light", True)
    sun.set_editor_property("dynamic_shadow_distance_movable_light", 4000.0)

    sky_actor = spawn(unreal.SkyLight, "SkyLight", unreal.Vector(0.0, 0.0, 500.0))
    sky = sky_actor.get_component_by_class(unreal.SkyLightComponent)
    sky.set_mobility(unreal.ComponentMobility.MOVABLE)
    sky.set_editor_property("source_type", unreal.SkyLightSourceType.SLS_CAPTURED_SCENE)
    sky.set_editor_property("real_time_capture", True)
    sky.set_editor_property("lower_hemisphere_is_black", False)
    sky.set_intensity(1.1)

    spawn_checkerboard_floor()

    # 4. Spawn Coliseum Hero SkeletalMeshActor + attach Rifle to mixamorig:RightHand.
    f0 = frames[0]
    hero_init_loc = vec_ue(f0["pos"])
    hero_init_yaw = BASE_YAW_DEG + YAW_SIGN * math.degrees(finite_float(f0["yaw_rad"]))
    hero_actor = spawn(
        unreal.SkeletalMeshActor,
        "Hero",
        hero_init_loc,
        unreal.Rotator(0.0, hero_init_yaw, 0.0),
    )
    sk_comp = hero_actor.skeletal_mesh_component
    sk_comp.set_skeletal_mesh_asset(hero_mesh)
    sk_comp.set_mobility(unreal.ComponentMobility.MOVABLE)
    sk_comp.set_editor_property("cast_shadow", True)
    sk_comp.set_editor_property(
        "visibility_based_anim_tick_option",
        unreal.VisibilityBasedAnimTickOption.ALWAYS_TICK_POSE_AND_REFRESH_BONES,
    )

    hand_socket = "RightHand" if sk_comp.does_socket_exist("RightHand") else "mixamorig:RightHand"
    assert sk_comp.does_socket_exist(hand_socket), f"Neither RightHand nor mixamorig:RightHand found on {hero_mesh.get_name()}"
    unreal.log(f"COLISEUM_RIFLE_SOCKET={hand_socket}")

    rifle_actor = spawn(unreal.StaticMeshActor, "Rifle", unreal.Vector(0.0, 0.0, 0.0), unreal.Rotator(0.0, 0.0, 0.0))
    rifle_comp = rifle_actor.static_mesh_component
    rifle_comp.set_static_mesh(rifle_mesh)
    rifle_comp.set_mobility(unreal.ComponentMobility.MOVABLE)
    rifle_comp.set_editor_property("cast_shadow", True)
    rifle_actor.attach_to_component(
        sk_comp,
        hand_socket,
        unreal.AttachmentRule.SNAP_TO_TARGET,
        unreal.AttachmentRule.SNAP_TO_TARGET,
        unreal.AttachmentRule.KEEP_WORLD,
        False,
    )

    # 5. Spawn CineCameraActor with exact matched filmback & 45 deg vertical FOV.
    eye0 = vec_ue(f0["camera_eye"])
    tgt0 = vec_ue(f0["camera_target"])
    rot0 = unreal.MathLibrary.find_look_at_rotation(eye0, tgt0)
    cam_actor = spawn(unreal.CineCameraActor, "Camera", eye0, rot0)
    lens = cam_actor.get_cine_camera_component()
    lens.set_editor_property("filmback", unreal.CameraFilmbackSettings(sensor_width=36.0, sensor_height=20.25))
    fov_y_deg = finite_float(f0.get("fov_y_deg", 45.0), 45.0)
    focal = 20.25 / (2.0 * math.tan(math.radians(fov_y_deg) / 2.0))
    lens.set_editor_property("current_focal_length", focal)
    lens.set_editor_property("override_custom_near_clipping_plane", True)
    lens.set_editor_property("custom_near_clipping_plane", 5.0)
    lens.set_editor_property("post_process_blend_weight", 1.0)
    post = lens.get_editor_property("post_process_settings")
    for prop, val in {
        "auto_exposure_method": unreal.AutoExposureMethod.AEM_MANUAL,
        "auto_exposure_bias": 0.0,
        "auto_exposure_apply_physical_camera_exposure": False,
        "vignette_intensity": 0.0,
        "depth_of_field_fstop": 0.0,
        "motion_blur_amount": 0.0,
        "bloom_intensity": 0.0,
    }.items():
        post.set_editor_property("override_" + prop, True)
        post.set_editor_property(prop, val)
    lens.set_editor_property("post_process_settings", post)

    # 6. Build LevelSequence (ColiseumAnimSeq, 480 frames @ 30 fps).
    seq = new_asset("ColiseumAnimSeq", unreal.LevelSequence, unreal.LevelSequenceFactoryNew())
    seq.set_display_rate(unreal.FrameRate(numerator=fps, denominator=1))
    seq.set_playback_start(0)
    seq.set_playback_end(total_frames)
    tick_res = seq.get_tick_resolution()
    ticks_per_frame = int(round((tick_res.numerator / float(tick_res.denominator)) / float(fps)))
    blend_ticks = 6 * ticks_per_frame  # 6-frame (0.20s) cross-fade overlap

    # 6a. Hero possessable: SkeletalAnimationTrack + 3DTransformTrack.
    hero_binding = seq.add_possessable(hero_actor)
    anim_track = hero_binding.add_track(unreal.MovieSceneSkeletalAnimationTrack)
    for idx, seg in enumerate(segments):
        s0 = int(seg["start_frame"])
        s1 = int(seg["end_frame"])
        clip_name = seg["clip"]
        anim_asset = anims[clip_name]

        r0 = -16 if idx == 0 else max(0, s0 - 3)
        r1 = min(total_frames, s1 + 3) if idx < len(segments) - 1 else s1 + 16

        sec = anim_track.add_section()
        sec.set_range(r0, r1)
        sec.set_row_index(idx % 2)
        params = sec.get_editor_property("params")
        params.set_editor_property("animation", anim_asset)
        sec.set_editor_property("params", params)
        try:
            easing = sec.get_editor_property("easing")
            if idx > 0:
                easing.set_editor_property("manual_ease_in_duration", blend_ticks)
            if idx < len(segments) - 1:
                easing.set_editor_property("manual_ease_out_duration", blend_ticks)
            sec.set_editor_property("easing", easing)
        except Exception as exc:
            unreal.log_warning(f"Could not set manual easing on {clip_name}: {exc}")

    hero_xform_track = hero_binding.add_track(unreal.MovieScene3DTransformTrack)
    hero_xform_sec = hero_xform_track.add_section()
    hero_xform_sec.set_range(0, total_frames)
    h_ch = hero_xform_sec.get_all_channels()
    # Channels: 0:LocX, 1:LocY, 2:LocZ, 3:RotX(Roll), 4:RotY(Pitch), 5:RotZ(Yaw)
    prev_h_yaw = None
    for fr in frames:
        fi = int(fr["frame"])
        loc = vec_ue(fr["pos"])
        yaw_deg = BASE_YAW_DEG + YAW_SIGN * math.degrees(finite_float(fr["yaw_rad"]))
        if prev_h_yaw is not None:
            yaw_deg = unwrap_deg(prev_h_yaw, yaw_deg)
        prev_h_yaw = yaw_deg

        add_key_linear(h_ch[0], fi, loc.x)
        add_key_linear(h_ch[1], fi, loc.y)
        add_key_linear(h_ch[2], fi, loc.z)
        add_key_linear(h_ch[3], fi, 0.0)
        add_key_linear(h_ch[4], fi, 0.0)
        add_key_linear(h_ch[5], fi, yaw_deg)

    # 6b. Camera possessable: 3DTransformTrack + CameraCutTrack.
    cam_binding = seq.add_possessable(cam_actor)
    cam_xform_track = cam_binding.add_track(unreal.MovieScene3DTransformTrack)
    cam_xform_sec = cam_xform_track.add_section()
    cam_xform_sec.set_range(0, total_frames)
    c_ch = cam_xform_sec.get_all_channels()
    prev_roll = None
    prev_pitch = None
    prev_yaw = None
    for fr in frames:
        fi = int(fr["frame"])
        eye = vec_ue(fr["camera_eye"])
        tgt = vec_ue(fr["camera_target"])
        rot = unreal.MathLibrary.find_look_at_rotation(eye, tgt)
        roll = finite_float(rot.roll)
        pitch = finite_float(rot.pitch)
        yaw = finite_float(rot.yaw)
        if prev_roll is not None:
            roll = unwrap_deg(prev_roll, roll)
            pitch = unwrap_deg(prev_pitch, pitch)
            yaw = unwrap_deg(prev_yaw, yaw)
        prev_roll, prev_pitch, prev_yaw = roll, pitch, yaw

        add_key_linear(c_ch[0], fi, eye.x)
        add_key_linear(c_ch[1], fi, eye.y)
        add_key_linear(c_ch[2], fi, eye.z)
        add_key_linear(c_ch[3], fi, roll)
        add_key_linear(c_ch[4], fi, pitch)
        add_key_linear(c_ch[5], fi, yaw)

    cut_track = seq.add_track(unreal.MovieSceneCameraCutTrack)
    cut_sec = cut_track.add_section()
    cut_sec.set_range(0, total_frames)
    cut_sec.set_camera_binding_id(seq.get_binding_id(cam_binding))
    assert asset_lib.save_loaded_asset(seq)

    # 7. Build MRQ Preset (MRQ_ColiseumAnim).
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)
    mrq = new_asset("MRQ_ColiseumAnim", unreal.MoviePipelinePrimaryConfig, unreal.MoviePipelinePrimaryConfigFactory())
    out_set = mrq.find_or_add_setting_by_class(unreal.MoviePipelineOutputSetting)
    out_set.set_editor_property("output_directory", unreal.DirectoryPath(path=str(FRAMES_DIR).replace("\\", "/")))
    out_set.set_editor_property("output_resolution", unreal.IntPoint(960, 540))
    out_set.set_editor_property("file_name_format", "frame_{frame_number}")
    out_set.set_editor_property("zero_pad_frame_numbers", 4)
    out_set.set_editor_property("override_existing_output", True)
    out_set.set_editor_property("use_custom_playback_range", True)
    out_set.set_editor_property("custom_start_frame", 0)
    out_set.set_editor_property("custom_end_frame", total_frames)

    aa = mrq.find_or_add_setting_by_class(unreal.MoviePipelineAntiAliasingSetting)
    aa.set_editor_property("spatial_sample_count", 1)
    aa.set_editor_property("temporal_sample_count", 1)
    aa.set_editor_property("engine_warm_up_count", 16)
    aa.set_editor_property("render_warm_up_count", 8)
    aa.set_editor_property("render_warm_up_frames", True)

    mrq.find_or_add_setting_by_class(unreal.MoviePipelineDeferredPassBase)
    mrq.find_or_add_setting_by_class(unreal.MoviePipelineImageSequenceOutput_PNG)
    assert asset_lib.save_loaded_asset(mrq)

    # 8. Save level and write setup receipt.
    assert level_sub.save_current_level()

    receipt = {
        "engine_version": unreal.SystemLibrary.get_engine_version(),
        "setup_seconds": round(time.perf_counter() - t0, 3),
        "map": MAP_PATH,
        "sequence": f"{CONTENT_ROOT}/ColiseumAnimSeq",
        "mrq_config": f"{CONTENT_ROOT}/MRQ_ColiseumAnim",
        "base_yaw_deg": BASE_YAW_DEG,
        "yaw_sign": YAW_SIGN,
        "hero_mesh": hero_mesh.get_path_name(),
        "hero_skeleton": hero_skeleton.get_path_name(),
        "hero_bounds_origin_cm": [bounds.origin.x, bounds.origin.y, bounds.origin.z],
        "hero_bounds_extent_cm": [bounds.box_extent.x, bounds.box_extent.y, bounds.box_extent.z],
        "rifle_mesh": rifle_mesh.get_path_name(),
        "animations": {k: v.get_path_name() for k, v in anims.items()},
        "total_frames": total_frames,
        "fps": fps,
        "resolution": [960, 540],
        "frames_dir": str(FRAMES_DIR),
    }
    receipt_path = PROJECT_DIR / "Logs" / "setup_receipt.json"
    receipt_path.parent.mkdir(parents=True, exist_ok=True)
    receipt_path.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    unreal.log("COLISEUM_UE_SETUP_OK " + json.dumps(receipt))


if __name__ == "__main__":
    main()
