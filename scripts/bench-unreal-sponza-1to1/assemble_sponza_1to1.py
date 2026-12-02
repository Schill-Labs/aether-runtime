"""Assemble the strict 1:1 Khronos Sponza map, CineCameras, LevelSequences, and MRQ configs in UE 5.8.4."""
from pathlib import Path
import json
import math
import unreal

project = Path(unreal.Paths.project_dir()).resolve()
contract = json.loads((project / "Input/contract_1to1.json").read_text(encoding="utf-8"))
imported = json.loads((project / "Logs/import.json").read_text(encoding="utf-8"))

actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
assets = unreal.EditorAssetLibrary
asset_tools = unreal.AssetToolsHelpers.get_asset_tools()

folder = "/Game/Sponza"
map_path = folder + "/Sponza1to1"

if assets.does_asset_exist(map_path):
    assert levels.load_level(map_path)
    for item in actors.get_all_level_actors():
        if item.get_actor_label().startswith("Sponza1to1_"):
            actors.destroy_actor(item)
else:
    assert levels.new_level(map_path)


def vec_ue(v):
    """Map Aether (x, y_up, z) meters -> Unreal (x, z, y_up) cm."""
    x, y, z = v
    return unreal.Vector(100.0 * x, 100.0 * z, 100.0 * y)


def spawn(cls, name, location=unreal.Vector(), rotation=unreal.Rotator()):
    actor = actors.spawn_actor_from_class(cls, location, rotation)
    assert actor, name
    actor.set_actor_label("Sponza1to1_" + name)
    return actor


# 1. Spawn all 103 Khronos Sponza StaticMesh parts (262,267 triangles).
for name, entry in sorted(imported["meshes"].items()):
    mesh = spawn(unreal.StaticMeshActor, name)
    mesh.static_mesh_component.set_static_mesh(unreal.load_asset(entry["asset"]))
    mesh.static_mesh_component.set_mobility(unreal.ComponentMobility.STATIC)

# 2. Directional Sun Light (exact direction, color, intensity, source angle).
sun_cfg = contract["sun"]
sun_dir = vec_ue(sun_cfg["direction_to_sun_aether"])
sun_rot = unreal.MathLibrary.find_look_at_rotation(sun_dir, unreal.Vector(0.0, 0.0, 0.0))
sun_actor = spawn(unreal.DirectionalLight, "Sun", unreal.Vector(), sun_rot)
sun = sun_actor.get_component_by_class(unreal.DirectionalLightComponent)
sun.set_mobility(unreal.ComponentMobility.MOVABLE)
sun.set_intensity(float(sun_cfg["intensity_lux"]))
sr, sg, sb = sun_cfg["color_linear"]
sun.set_light_color(unreal.LinearColor(sr, sg, sb, 1.0))
sun.set_editor_property("cast_shadows", bool(sun_cfg["cast_shadows"]))
sun.set_editor_property("light_source_angle", float(sun_cfg["source_angle_deg"]))

# 3. SkyLight (Courtyard.hdr, exact cubemap orientation).
sky_cfg = contract["sky"]
sky_actor = spawn(unreal.SkyLight, "Sky")
sky = sky_actor.get_component_by_class(unreal.SkyLightComponent)
sky.set_mobility(unreal.ComponentMobility.MOVABLE)
sky.set_editor_property("source_type", unreal.SkyLightSourceType.SLS_SPECIFIED_CUBEMAP)
sky.set_editor_property("cubemap", unreal.load_asset(imported["sky"]))
sky.set_editor_property("source_cubemap_angle", float(sky_cfg["ue_source_cubemap_angle_deg"]))
sky.set_editor_property("lower_hemisphere_is_black", False)
sky.set_editor_property("real_time_capture", False)
sky.set_intensity(float(sky_cfg["intensity"]))

# 4. Four Dynamic Atrium Brazier Point Lights (exact positions, SI candelas, radius).
for idx, pl_cfg in enumerate(contract["point_lights"]):
    loc = vec_ue(pl_cfg["position_aether"])
    pl_actor = spawn(unreal.PointLight, f"Brazier_{idx}", loc)
    pl = pl_actor.get_component_by_class(unreal.PointLightComponent)
    pl.set_mobility(unreal.ComponentMobility.MOVABLE)
    pl.set_editor_property("intensity_units", unreal.LightUnits.CANDELAS)
    pl.set_intensity(float(pl_cfg["intensity_cd"]))
    pr, pg, pb = pl_cfg["color_linear"]
    pl.set_light_color(unreal.LinearColor(pr, pg, pb, 1.0))
    pl.set_editor_property("attenuation_radius", float(pl_cfg["radius_m"]) * 100.0)
    pl.set_editor_property("source_radius", float(pl_cfg["source_radius_m"]) * 100.0)
    pl.set_editor_property("cast_shadows", bool(pl_cfg["cast_shadows"]))


def make_camera(cam_name, eye_m, aim_m):
    eye = vec_ue(eye_m)
    aim = vec_ue(aim_m)
    rot = unreal.MathLibrary.find_look_at_rotation(eye, aim)
    cam = spawn(unreal.CineCameraActor, f"Camera_{cam_name}", eye, rot)
    lens = cam.get_cine_camera_component()
    lens.set_editor_property("filmback", unreal.CameraFilmbackSettings(sensor_width=36.0, sensor_height=20.25))
    focal = 20.25 / (2.0 * math.tan(math.radians(contract["vertical_fov_deg"]) / 2.0))
    lens.set_editor_property("current_focal_length", focal)
    lens.set_editor_property("override_custom_near_clipping_plane", True)
    lens.set_editor_property("custom_near_clipping_plane", float(contract["near_m"]) * 100.0)
    lens.set_editor_property("post_process_blend_weight", 1.0)
    post = lens.get_editor_property("post_process_settings")
    for prop, val in {
        "auto_exposure_method": unreal.AutoExposureMethod.AEM_MANUAL,
        "auto_exposure_bias": 0.0,
        "auto_exposure_apply_physical_camera_exposure": False,
        "vignette_intensity": float(contract["vignette_intensity"]),
        "depth_of_field_fstop": 0.0,
        "motion_blur_amount": 0.0,
        "bloom_intensity": 0.0,
        "path_tracing_max_bounces": 8,
        "path_tracing_enable_denoiser": False,
    }.items():
        post.set_editor_property("override_" + prop, True)
        post.set_editor_property(prop, val)
    lens.set_editor_property("post_process_settings", post)
    return cam


def new_asset(label, cls, factory):
    path = folder + "/" + label
    if assets.does_asset_exist(path):
        assert assets.delete_asset(path)
    return asset_tools.create_asset(label, folder, cls, factory)


w_ref, h_ref = contract["extent_ref"]
cameras = {}
for cam_name, cam_cfg in contract["cameras"].items():
    cam = make_camera(cam_name, cam_cfg["eye"], cam_cfg["aim"])
    cameras[cam_name] = cam

    seq_name = f"Sponza1to1_{cam_name}Shot"
    seq = new_asset(seq_name, unreal.LevelSequence, unreal.LevelSequenceFactoryNew())
    seq.set_display_rate(unreal.FrameRate(numerator=30, denominator=1))
    seq.set_playback_start(0)
    seq.set_playback_end(1)
    binding = seq.add_possessable(cam)
    cut = seq.add_track(unreal.MovieSceneCameraCutTrack).add_section()
    cut.set_range(0, 1)
    cut.set_camera_binding_id(seq.get_binding_id(binding))
    assert assets.save_loaded_asset(seq)

    # Create MRQ presets: HW Lumen Epic (1 spp + 48 warmup) & Undenoised Path Tracer Ground Truth (512 spp).
    for mode, samples in [("Lumen", 1), ("PathConverged", 512)]:
        is_path = samples > 1
        preset_name = f"MRQ_{mode}_{cam_name}"
        cfg = new_asset(preset_name, unreal.MoviePipelinePrimaryConfig, unreal.MoviePipelinePrimaryConfigFactory())
        output = cfg.find_or_add_setting_by_class(unreal.MoviePipelineOutputSetting)
        output.set_editor_property("output_directory", unreal.DirectoryPath(path=str(project / "Images" / f"{mode}_{cam_name}")))
        output.set_editor_property("output_resolution", unreal.IntPoint(int(w_ref), int(h_ref)))
        output.set_editor_property("file_name_format", f"{mode}_{cam_name}.{{frame_number}}")
        output.set_editor_property("override_existing_output", True)
        aa = cfg.find_or_add_setting_by_class(unreal.MoviePipelineAntiAliasingSetting)
        aa.set_editor_property("spatial_sample_count", samples)
        aa.set_editor_property("temporal_sample_count", 1)
        aa.set_editor_property("engine_warm_up_count", 32)
        aa.set_editor_property("render_warm_up_count", 0 if is_path else 48)
        aa.set_editor_property("render_warm_up_frames", not is_path)
        path_cls = unreal.MoviePipelineDeferredPass_PathTracer if is_path else unreal.MoviePipelineDeferredPassBase
        rpass = cfg.find_or_add_setting_by_class(path_cls)
        rpass.set_editor_property("accumulator_includes_alpha", True)
        cfg.find_or_add_setting_by_class(unreal.MoviePipelineImageSequenceOutput_EXR)
        cfg.find_or_add_setting_by_class(unreal.MoviePipelineImageSequenceOutput_PNG)
        color = cfg.find_or_add_setting_by_class(unreal.MoviePipelineColorSetting)
        color.set_editor_property("disable_tone_curve", True)
        cvars = cfg.find_or_add_setting_by_class(unreal.MoviePipelineConsoleVariableSetting)
        cvars.add_or_update_console_variable("r.Lumen.HardwareRayTracing", 1.0)
        cvars.add_or_update_console_variable("r.Lumen.Reflections.HardwareRayTracing", 1.0)
        if is_path:
            cvars.add_or_update_console_variable("r.PathTracing.Denoiser", 0.0)
        assert assets.save_loaded_asset(cfg)

# Auto-play Hero camera sequence in standalone -game viewport timing runs (no player pawn visible!).
live_seq = new_asset("Sponza1to1_LiveHero", unreal.LevelSequence, unreal.LevelSequenceFactoryNew())
live_seq.set_display_rate(unreal.FrameRate(numerator=60, denominator=1))
live_seq.set_playback_start(0)
live_seq.set_playback_end(1800)
live_bind = live_seq.add_possessable(cameras["Hero"])
live_cut = live_seq.add_track(unreal.MovieSceneCameraCutTrack).add_section()
live_cut.set_range(0, 1800)
live_cut.set_camera_binding_id(live_seq.get_binding_id(live_bind))
assert assets.save_loaded_asset(live_seq)

player = spawn(unreal.LevelSequenceActor, "LivePlayer")
player.set_sequence(live_seq)
pb = player.get_editor_property("playback_settings")
pb.set_editor_property("auto_play", True)
pb.set_editor_property("loop_count", unreal.MovieSceneSequenceLoopCount(value=-1))
player.set_editor_property("playback_settings", pb)

assert levels.save_current_level()
receipt = {
    "map": map_path,
    "meshes": len(imported["meshes"]),
    "cameras": list(contract["cameras"].keys()),
    "presets": ["Lumen_Hero", "PathConverged_Hero", "Lumen_Holdout", "PathConverged_Holdout"],
    "path_samples": 512,
    "path_bounces": 8,
}
(project / "Logs/sponza-1to1-scene.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
unreal.log("AETHER_SPONZA_1TO1_READY " + json.dumps(receipt))
