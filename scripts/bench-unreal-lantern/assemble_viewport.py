import json
from pathlib import Path

import unreal

base = Path(unreal.Paths.project_dir())
folder = "/Game/Studio"
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
assert levels.load_level(folder + "/LanternStudio")
actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
camera = next(actor for actor in actors.get_all_level_actors() if actor.get_actor_label() == "Studio_Camera")
sky = next(actor for actor in actors.get_all_level_actors() if actor.get_actor_label() == "Studio_Sky")
assert sky.get_component_by_class(unreal.SkyLightComponent).get_editor_property("source_cubemap_angle") == 270

library = unreal.EditorAssetLibrary
name = "LanternRealtime"
asset_tools = unreal.AssetToolsHelpers.get_asset_tools()
assert not library.does_asset_exist(folder + "/" + name)
sequence = asset_tools.create_asset(name, folder, unreal.LevelSequence, unreal.LevelSequenceFactoryNew())
assert sequence
sequence.set_display_rate(unreal.FrameRate(numerator=60, denominator=1))
sequence.set_playback_start(0)
sequence.set_playback_end(7200)
binding = sequence.add_possessable(camera)
cut = sequence.add_track(unreal.MovieSceneCameraCutTrack).add_section()
cut.set_range(0, 7200)
cut.set_camera_binding_id(sequence.get_binding_id(binding))
assert library.save_loaded_asset(sequence)

player = actors.spawn_actor_from_class(unreal.LevelSequenceActor, unreal.Vector(), unreal.Rotator())
assert player
player.set_actor_label("Studio_RuntimeCameraPlayback")
player.set_sequence(sequence)
settings = player.get_editor_property("playback_settings")
settings.set_editor_property("auto_play", True)
player.set_editor_property("playback_settings", settings)
assert player.get_editor_property("playback_settings").get_editor_property("auto_play")
assert levels.save_current_level()

lens = camera.get_cine_camera_component()
details = {
    "map": folder + "/LanternStudio",
    "sequence": folder + "/" + name,
    "durationSeconds": 120,
    "autoplay": True,
    "cameraLabel": camera.get_actor_label(),
    "horizontalFov": lens.get_editor_property("field_of_view"),
    "focalLengthMm": lens.get_editor_property("current_focal_length"),
    "sceneSkyCaptureNativeDegrees": 270,
}
(base / "Logs" / "viewport-scene.json").write_text(json.dumps(details, indent=2)+"\n", encoding="utf-8")
unreal.log("UECMP_VIEWPORT " + json.dumps(details))
