"""Assemble the isolated UE standalone map, lights and shared traversal."""
from pathlib import Path
import json
import math
import unreal

project = Path(unreal.Paths.project_dir())
contract = json.loads((project / "Input/contract.json").read_text())
imported = json.loads((project / "Logs/import.json").read_text())
actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
assets = unreal.EditorAssetLibrary
asset_tools = unreal.AssetToolsHelpers.get_asset_tools()
map_path = "/Game/Sponza/Traversal"
sequence_path = "/Game/Sponza/TravelCamera"

if assets.does_asset_exist(map_path):
    assert levels.load_level(map_path)
    for item in actors.get_all_level_actors():
        if item.get_actor_label().startswith("SponzaBench_"):
            actors.destroy_actor(item)
else:
    assert levels.new_level(map_path)


def vector(values):
    x, y, z = values
    return unreal.Vector(100*x, 100*z, 100*y)


def triples(value):
    return [value.x, value.y, value.z]


def spawn(cls, name, location=unreal.Vector(), rotation=unreal.Rotator()):
    actor = actors.spawn_actor_from_class(cls, location, rotation)
    assert actor
    actor.set_actor_label("SponzaBench_" + name)
    return actor


for name, entry in sorted(imported["meshes"].items()):
    mesh = spawn(unreal.StaticMeshActor, name)
    mesh.static_mesh_component.set_static_mesh(unreal.load_asset(entry["asset"]))
    mesh.static_mesh_component.set_mobility(unreal.ComponentMobility.STATIC)


def linear(channel):
    channel = channel / 255
    return channel / 12.92 if channel <= .04045 else ((channel + .055)/1.055)**2.4


light_setup = contract["lights"]
for role, shadow in (("sun", True), ("fill", False)):
    direction = vector(light_setup[f"direct_{role}_direction"])
    rotation = unreal.MathLibrary.find_look_at_rotation(direction, unreal.Vector())
    actor = spawn(unreal.DirectionalLight, role, unreal.Vector(), rotation)
    light = actor.get_component_by_class(unreal.DirectionalLightComponent)
    light.set_mobility(unreal.ComponentMobility.MOVABLE)
    light.set_intensity(light_setup[f"{role}_intensity"])
    light.set_light_color(unreal.LinearColor(*(linear(c) for c in bytes.fromhex(light_setup[f"{role}_srgb"])),1))
    light.set_editor_property("cast_shadows", shadow)

sky_actor = spawn(unreal.SkyLight, "sky")
sky = sky_actor.get_component_by_class(unreal.SkyLightComponent)
sky.set_mobility(unreal.ComponentMobility.MOVABLE)
sky.set_editor_property("source_type", unreal.SkyLightSourceType.SLS_SPECIFIED_CUBEMAP)
sky.set_editor_property("cubemap", unreal.load_asset(imported["sky"]))
sky.set_editor_property("source_cubemap_angle", 270)
sky.set_editor_property("lower_hemisphere_is_black", False)
sky.set_editor_property("real_time_capture", False)
sky.set_intensity(1.0)

poses = contract["poses"]
eye, aim = vector(poses[0]["eye"]), vector(poses[0]["aim"])
camera = spawn(unreal.CineCameraActor, "camera", eye, unreal.MathLibrary.find_look_at_rotation(eye, aim))
lens = camera.get_cine_camera_component()
lens.set_editor_property("filmback", unreal.CameraFilmbackSettings(sensor_width=36.0, sensor_height=20.25))
lens.set_editor_property("current_focal_length", 20.25 / (2 * math.tan(math.radians(contract["vertical_fov"])/2)))
lens.set_editor_property("override_custom_near_clipping_plane", True)
lens.set_editor_property("custom_near_clipping_plane", 10.0)
lens.set_editor_property("post_process_blend_weight", 1.0)
post = lens.get_editor_property("post_process_settings")
for name, value in {
    "auto_exposure_method": unreal.AutoExposureMethod.AEM_MANUAL,
    "auto_exposure_bias": math.log2(light_setup["exposure_multiplier"]),
    "auto_exposure_apply_physical_camera_exposure": False,
    "depth_of_field_fstop": 0.0,
    "motion_blur_amount": 0.0,
}.items():
    post.set_editor_property("override_" + name, True)
    post.set_editor_property(name, value)
lens.set_editor_property("post_process_settings", post)

if assets.does_asset_exist(sequence_path):
    assert assets.delete_asset(sequence_path)
seq = asset_tools.create_asset("TravelCamera", "/Game/Sponza", unreal.LevelSequence, unreal.LevelSequenceFactoryNew())
assert seq
seq.set_display_rate(unreal.FrameRate(numerator=60, denominator=1))
seq.set_playback_start(0)
seq.set_playback_end(len(poses) + 30)
binding = seq.add_possessable(camera)
transform = binding.add_track(unreal.MovieScene3DTransformTrack).add_section()
transform.set_range(0, len(poses) + 30)
channels = unreal.MovieSceneSectionExtensions.get_all_channels(transform)
assert len(channels) >= 6
last_angles = None
for i, pose in enumerate(poses):
    point = vector(pose["eye"])
    r = unreal.MathLibrary.find_look_at_rotation(point, vector(pose["aim"]))
    angles = [r.roll, r.pitch, r.yaw]
    if last_angles:
        angles = [previous + ((value-previous+180) % 360 - 180) for previous, value in zip(last_angles, angles)]
    last_angles = angles
    for channel, value in zip(channels[:6], triples(point) + angles, strict=True):
        channel.add_key(unreal.FrameNumber(value=i), value, interpolation=unreal.MovieSceneKeyInterpolation.LINEAR)
assert all(len(ch.get_keys()) == len(poses) for ch in channels[:6])
cut = seq.add_track(unreal.MovieSceneCameraCutTrack).add_section()
cut.set_range(0, len(poses) + 30)
cut.set_camera_binding_id(seq.get_binding_id(binding))
assert assets.save_loaded_asset(seq)
player = spawn(unreal.LevelSequenceActor, "playback")
player.set_sequence(seq)
settings = player.get_editor_property("playback_settings")
settings.set_editor_property("auto_play", True)
player.set_editor_property("playback_settings", settings)
assert player.get_editor_property("playback_settings").get_editor_property("auto_play")
assert levels.save_current_level()

receipt = {
    "map": map_path, "sequence": sequence_path, "autoplay": True,
    "camera_keys_per_transform_axis": len(poses), "path_fps": 60,
    "warmup_ticks": contract["times"]["warmup_frames"], "sample_ticks": contract["times"]["sample_frames"],
    "eye_start_ue_cm": triples(eye), "aim_start_ue_cm": triples(aim),
    "eye_final_ue_cm": triples(vector(poses[-1]["eye"])),
    "horizontal_fov": lens.get_editor_property("field_of_view"),
    "vertical_fov": contract["vertical_fov"],
    "mesh_actors": len(imported["meshes"]),
    "lights": light_setup,
}
(project / "Logs/viewport-scene.json").write_text(json.dumps(receipt, indent=2) + "\n")
unreal.log("AETHER_SPONZA_VIEWPORT " + json.dumps(receipt))
