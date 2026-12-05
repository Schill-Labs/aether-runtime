"""The scriptable subset of the twenty editor tasks, timed inside Unreal Editor 5.8.

Run headless against an empty project that enables PythonScriptPlugin and
EditorScriptingUtilities:

    UnrealEditor-Cmd.exe <project>.uproject -run=pythonscript -script=unreal_tasks.py
        -nullrhi -unattended -nosplash

Environment: UE_TASK_SOURCES is a folder holding Lantern.glb, quad.fbx, paint.png and sky.hdr;
UE_TASK_OUT is the JSON file to write. Times are the machine time of the API calls with no frame
drawn (-nullrhi), so they flatter Unreal compared with the Studio figures, which include a frame.
"""

import json
import os
import time
import traceback

import unreal

SOURCES = os.environ["UE_TASK_SOURCES"]
OUT = os.environ["UE_TASK_OUT"]

actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
assets = unreal.get_editor_subsystem(unreal.EditorAssetSubsystem)
CUBE = unreal.load_asset("/Engine/BasicShapes/Cube")
results = []


def check(condition, why):
    if not condition:
        raise RuntimeError(why)


def spawn_mesh(mesh, location):
    # spawn_actor_from_object returns nothing in a commandlet, so spawn the actor and set its mesh.
    actor = actors.spawn_actor_from_class(unreal.StaticMeshActor, location)
    check(actor, "spawn failed")
    actor.static_mesh_component.set_mobility(unreal.ComponentMobility.MOVABLE)
    check(actor.static_mesh_component.set_static_mesh(mesh), "mesh not set")
    return actor


def spawn_cube(x, y, z):
    return spawn_mesh(CUBE, unreal.Vector(x, y, z))


def import_file(name, folder="/Game/Tasks"):
    task = unreal.AssetImportTask()
    task.filename = os.path.join(SOURCES, name)
    task.destination_path = folder + "/" + name.replace(".", "_")
    task.automated = True
    task.replace_existing = True
    task.save = False
    unreal.AssetToolsHelpers.get_asset_tools().import_asset_tasks([task])
    imported = list(task.imported_object_paths)
    if not imported:
        imported = list(assets.list_assets(task.destination_path, recursive=True))
    check(imported, "nothing imported from " + name)
    return imported


def new_level():
    check(levels.new_level("/Game/Tasks/Level%d" % int(time.time() * 1000)), "no level")


def place_fifty():
    placed = [spawn_cube((i % 10) * 200, (i // 10) * 200, 50) for i in range(50)]
    check(all(placed), "spawn failed")


def transform_selection():
    group = [spawn_cube(100, 0, 0), spawn_cube(300, 0, 0)]
    actors.set_selected_level_actors(group)  # reads back empty in a commandlet
    for a in group:
        a.add_actor_world_offset(unreal.Vector(0, 0, 200), False, False)
        a.add_actor_world_rotation(unreal.Rotator(0, 0, 90), False, False)
        a.set_actor_scale3d(unreal.Vector(2, 2, 2))
    check(abs(group[0].get_actor_location().z - 200) < 0.1, "not moved")


def group_and_reparent():
    parent, child = spawn_cube(0, 0, 0), spawn_cube(900, 0, 100)
    rule = unreal.AttachmentRule.KEEP_WORLD
    child.attach_to_actor(parent, "", rule, rule, rule, False)
    parent.add_actor_world_offset(unreal.Vector(0, 0, 500), False, False)
    check(abs(child.get_actor_location().z - 600) < 0.1, "child did not follow")


def live_material():
    tools = unreal.AssetToolsHelpers.get_asset_tools()
    instance = tools.create_asset(
        "MI_Paint%d" % int(time.time() * 1000), "/Game/Tasks",
        unreal.MaterialInstanceConstant, unreal.MaterialInstanceConstantFactoryNew())
    base = unreal.load_asset("/Engine/BasicShapes/BasicShapeMaterial")
    unreal.MaterialEditingLibrary.set_material_instance_parent(instance, base)
    spawn_cube(0, 0, 0).static_mesh_component.set_material(0, instance)
    unreal.MaterialEditingLibrary.set_material_instance_vector_parameter_value(
        instance, "Color", unreal.LinearColor(0.05, 0.9, 0.05, 1))


def gltf():
    import_file("Lantern.glb")


def fbx():
    import_file("quad.fbx")


def textures():
    import_file("paint.png")
    import_file("sky.hdr")


def place_asset():
    mesh = next(
        (m for m in (unreal.load_asset(p) for p in import_file("Lantern.glb", "/Game/Placed"))
         if isinstance(m, unreal.StaticMesh)), None)
    if mesh is None:
        found = assets.list_assets("/Game/Placed", recursive=True)
        mesh = next(m for m in (unreal.load_asset(p) for p in found) if isinstance(m, unreal.StaticMesh))
    spawn_mesh(mesh, unreal.Vector(700, -300, 100))


def lights():
    for kind, x in ((unreal.PointLight, 0), (unreal.SpotLight, 300), (unreal.DirectionalLight, 600)):
        light = actors.spawn_actor_from_class(kind, unreal.Vector(x, 0, 400))
        light.light_component.set_intensity(3.5)
        light.light_component.set_light_color(unreal.LinearColor(1.0, 0.5, 0.2, 1))


def camera_shot():
    camera = actors.spawn_actor_from_class(unreal.CineCameraActor, unreal.Vector(400, 400, 300))
    camera.set_actor_rotation(unreal.Rotator(0, -20, -135), False)
    check(camera, "no camera")


def save_and_reopen():
    path = "/Game/Tasks/Saved%d" % int(time.time() * 1000)
    check(levels.new_level(path), "no level")
    spawn_cube(0, 0, 0)
    check(levels.save_current_level(), "not saved")
    check(levels.new_level(path + "_other"), "no second level")
    check(levels.load_level(path), "not reopened")
    check(any(isinstance(a, unreal.StaticMeshActor) for a in actors.get_all_level_actors()), "lost")


def find_asset():
    found = [p for p in assets.list_assets("/Game", recursive=True) if "lantern" in p.lower()]
    check(found, "not found")


# (task number, function or None, reason when it cannot be timed this way)
TASKS = [
    (1, new_level, ""), (2, place_fifty, ""), (3, transform_selection, ""),
    (4, group_and_reparent, ""), (5, None, "box selection needs a drawn viewport"),
    (6, live_material, ""), (7, gltf, ""), (8, fbx, ""), (9, textures, ""),
    (10, place_asset, ""), (11, lights, ""), (12, camera_shot, ""),
    (13, None, "landscape sculpting has no scripted equivalent used here"),
    (14, None, "the foliage brush is interactive"),
    (15, None, "editor undo was not driven from the commandlet"),
    (16, save_and_reopen, ""), (17, None, "play in editor needs the interactive editor"),
    (18, None, "play in editor needs the interactive editor"), (19, find_asset, ""),
    (20, None, "prefab overrides map to Blueprint editing, not attempted"),
]


def main():
    for number, fn, why in TASKS:
        row = {"task": number, "scripted_ms": None, "status": "unknown", "note": why}
        if fn is not None:
            start = time.perf_counter()
            try:
                fn()
                row["scripted_ms"] = round((time.perf_counter() - start) * 1000, 1)
                row["status"] = "done"
            except Exception as error:  # a failed task is a result, not a crash
                row["note"] = "%s" % error
                unreal.log_warning(traceback.format_exc())
        results.append(row)
        with open(OUT, "w", encoding="utf-8") as handle:
            json.dump({"engine": unreal.SystemLibrary.get_engine_version(), "tasks": results},
                      handle, indent=2)


main()
