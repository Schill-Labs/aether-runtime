import base64
import json
import math
import pathlib
import struct
import time
import unreal

project = pathlib.Path(unreal.Paths.project_dir()).resolve()
contract = json.loads((project / "Input/contract.json").read_text(encoding="utf-8"))
receipt = json.loads((project / "Logs/import-receipt.json").read_text(encoding="utf-8"))
asset_tools = unreal.AssetToolsHelpers.get_asset_tools()
actor_subsystem = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
folder = "/Game/Studio"
map_path = folder + "/LanternStudio"
if unreal.EditorAssetLibrary.does_asset_exist(map_path):
    assert levels.load_level(map_path)
    for old in actor_subsystem.get_all_level_actors():
        if old.get_actor_label().startswith("Studio_"):
            actor_subsystem.destroy_actor(old)
else:
    assert levels.new_level(map_path)

def vector(values):
    x,y,z = values
    return unreal.Vector(100*x, 100*z, 100*y)

def spawn(cls, label, location, rotation=unreal.Rotator()):
    result = actor_subsystem.spawn_actor_from_class(cls,location,rotation)
    assert result, label
    result.set_actor_label("Studio_" + label)
    return result

def mesh_actor(label, mesh, location, scale):
    actor = spawn(unreal.StaticMeshActor,label,location)
    actor.static_mesh_component.set_static_mesh(mesh)
    actor.static_mesh_component.set_mobility(unreal.ComponentMobility.MOVABLE)
    actor.set_actor_scale3d(unreal.Vector(scale,scale,scale))
    return actor

for asset in receipt["assets"]:
    if asset["class"] == "StaticMesh":
        mesh = unreal.load_asset(asset["asset"])
        mesh_actor(mesh.get_name(),mesh,vector(contract["lanternTranslation"]),contract["lanternScale"])

# Match Aether's circular studio floor at the same physical size.
positions = [[0.0,0.0,0.0]] + [
    [80.0*math.cos(i*math.tau/96),0.0,80.0*math.sin(i*math.tau/96)] for i in range(96)
]
indices = [idx for i in range(96) for idx in (0, ((i+1)%96)+1, i+1)]
flat = [component for point in positions for component in point]
normals = [0.0,1.0,0.0]*len(positions)
vertex_bytes = len(flat)*4
blob = struct.pack("<"+"f"*(len(flat)+len(normals))+"H"*len(indices),*flat,*normals,*indices)
ground_path = project / "Input/StudioGround.gltf"
ground_path.write_text(json.dumps({
    "asset":{"version":"2.0"}, "scene":0,"scenes":[{"nodes":[0]}],
    "nodes":[{"mesh":0,"name":"StudioGround"}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2}]}],
    "buffers":[{"byteLength":len(blob),"uri":"data:application/octet-stream;base64,"+base64.b64encode(blob).decode()}],
    "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":vertex_bytes,"target":34962},
                   {"buffer":0,"byteOffset":vertex_bytes,"byteLength":vertex_bytes,"target":34962},
                   {"buffer":0,"byteOffset":2*vertex_bytes,"byteLength":len(indices)*2,"target":34963}],
    "accessors":[{"bufferView":0,"componentType":5126,"count":len(positions),"type":"VEC3","min":[-80,0,-80],"max":[80,0,80]},
                 {"bufferView":1,"componentType":5126,"count":len(positions),"type":"VEC3"},
                 {"bufferView":2,"componentType":5123,"count":len(indices),"type":"SCALAR","min":[0],"max":[96]}],
}), encoding="utf-8")
task = unreal.AssetImportTask()
for prop,value in {"filename":str(ground_path),"destination_path":folder+"/Ground",
                   "automated":True,"replace_existing":True,"save":True}.items():
    task.set_editor_property(prop,value)
asset_tools.import_asset_tasks([task])
ground_mesh = next(obj for obj in task.get_objects() if isinstance(obj,unreal.StaticMesh))
ground = mesh_actor("Ground",ground_mesh,unreal.Vector(),1.0)

def srgb_to_linear(value):
    return value/12.92 if value <= .04045 else ((value+.055)/1.055)**2.4

material_path = folder + "/GroundMatte"
material = unreal.load_asset(material_path) if unreal.EditorAssetLibrary.does_asset_exist(material_path) else asset_tools.create_asset(
    "GroundMatte",folder,unreal.Material,unreal.MaterialFactoryNew())
unreal.MaterialEditingLibrary.delete_all_material_expressions(material)
rgb = [srgb_to_linear(channel/255.0) for channel in bytes.fromhex(contract["groundSRGB"][1:])]
color = unreal.MaterialEditingLibrary.create_material_expression(material,unreal.MaterialExpressionConstant3Vector,0,0)
color.set_editor_property("constant",unreal.LinearColor(*rgb,1.0))
unreal.MaterialEditingLibrary.connect_material_property(color,"",unreal.MaterialProperty.MP_BASE_COLOR)
for value,destination,y in [(contract["groundRoughness"],unreal.MaterialProperty.MP_ROUGHNESS,120),
                            (contract["groundMetallic"],unreal.MaterialProperty.MP_METALLIC,240)]:
    constant = unreal.MaterialEditingLibrary.create_material_expression(material,unreal.MaterialExpressionConstant,0,y)
    constant.set_editor_property("r",value)
    unreal.MaterialEditingLibrary.connect_material_property(constant,"",destination)
unreal.MaterialEditingLibrary.recompile_material(material)
ground.static_mesh_component.set_material(0,material)
unreal.EditorAssetLibrary.save_loaded_asset(material)

sky = spawn(unreal.SkyLight,"Sky",unreal.Vector())
lighting = sky.get_component_by_class(unreal.SkyLightComponent)
lighting.set_mobility(unreal.ComponentMobility.MOVABLE)
lighting.set_editor_property("source_type",unreal.SkyLightSourceType.SLS_SPECIFIED_CUBEMAP)
cube_path = next(asset["asset"] for asset in receipt["assets"] if asset["class"]=="TextureCube")
lighting.set_editor_property("cubemap",unreal.load_asset(cube_path))
# UE long-lat imports evaluate atan2(x,-z) where Three evaluates atan2(z,x).
# Specified-cubemap capture rotates world lookup by this angle about Unreal +Z.
source_yaw = (contract["environmentYaw"] - 90.0) % 360.0
lighting.set_editor_property("source_cubemap_angle", source_yaw)
assert math.isclose(lighting.get_editor_property("source_cubemap_angle"), source_yaw)
lighting.set_intensity(contract["environmentIntensity"])
lighting.set_editor_property("lower_hemisphere_is_black",False)
lighting.set_editor_property("real_time_capture",False)

eye, target = vector(contract["cameraEye"]), vector(contract["cameraTarget"])
rot = unreal.MathLibrary.find_look_at_rotation(eye,target)
camera = spawn(unreal.CineCameraActor,"Camera",eye,rot)
lens = camera.get_cine_camera_component()
sensor = unreal.CameraFilmbackSettings(sensor_width=36.0,sensor_height=20.25)
lens.set_editor_property("filmback",sensor)
focal = 20.25/(2*math.tan(math.radians(contract["verticalFov"]/2)))
lens.set_editor_property("current_focal_length",focal)
lens.set_editor_property("override_custom_near_clipping_plane",True)
lens.set_editor_property("custom_near_clipping_plane",contract["cameraNear"]*100)
lens.set_editor_property("post_process_blend_weight",1.0)
post = lens.get_editor_property("post_process_settings")
for name,value in {
    "auto_exposure_method":unreal.AutoExposureMethod.AEM_MANUAL,
    "auto_exposure_bias":0.0, "auto_exposure_apply_physical_camera_exposure":False,
    "path_tracing_max_bounces":8, "path_tracing_enable_denoiser":False,
}.items():
    post.set_editor_property("override_"+name,True)
    post.set_editor_property(name,value)
lens.set_editor_property("post_process_settings",post)

def new_asset(label,cls,factory):
    path = folder+"/"+label
    if unreal.EditorAssetLibrary.does_asset_exist(path):
        assert unreal.EditorAssetLibrary.delete_asset(path)
    return asset_tools.create_asset(label,folder,cls,factory)

sequence = new_asset("LanternShot",unreal.LevelSequence,unreal.LevelSequenceFactoryNew())
sequence.set_display_rate(unreal.FrameRate(numerator=30,denominator=1))
sequence.set_playback_start(0)
sequence.set_playback_end(1)
binding = sequence.add_possessable(camera)
cut = sequence.add_track(unreal.MovieSceneCameraCutTrack).add_section()
cut.set_range(0,1)
cut.set_camera_binding_id(sequence.get_binding_id(binding))
unreal.EditorAssetLibrary.save_loaded_asset(sequence)

for label, samples in [("Lumen", 1), ("PathReference", 64), ("PathConverged", 1024)]:
    is_path = samples > 1
    cfg = new_asset(label,unreal.MoviePipelinePrimaryConfig,unreal.MoviePipelinePrimaryConfigFactory())
    output = cfg.find_or_add_setting_by_class(unreal.MoviePipelineOutputSetting)
    output.set_editor_property("output_directory",unreal.DirectoryPath(path=str(project / "Images" / label)))
    output.set_editor_property("output_resolution",unreal.IntPoint(1280,720))
    output.set_editor_property("file_name_format",label+".{frame_number}")
    output.set_editor_property("override_existing_output",True)
    aa = cfg.find_or_add_setting_by_class(unreal.MoviePipelineAntiAliasingSetting)
    aa.set_editor_property("spatial_sample_count",samples)
    aa.set_editor_property("temporal_sample_count",1)
    aa.set_editor_property("engine_warm_up_count",32)
    aa.set_editor_property("render_warm_up_count",0 if is_path else 48)
    aa.set_editor_property("render_warm_up_frames",not is_path)
    path_class = unreal.MoviePipelineDeferredPass_PathTracer if is_path else unreal.MoviePipelineDeferredPassBase
    render_pass = cfg.find_or_add_setting_by_class(path_class)
    render_pass.set_editor_property("accumulator_includes_alpha",True)
    cfg.find_or_add_setting_by_class(unreal.MoviePipelineImageSequenceOutput_PNG)
    cfg.find_or_add_setting_by_class(unreal.MoviePipelineImageSequenceOutput_EXR)
    color = cfg.find_or_add_setting_by_class(unreal.MoviePipelineColorSetting)
    color.set_editor_property("disable_tone_curve",True)
    if label == "PathConverged":
        cvars = cfg.find_or_add_setting_by_class(unreal.MoviePipelineConsoleVariableSetting)
        assert cvars.add_or_update_console_variable("r.PathTracing.Denoiser", 0.0)
    assert unreal.EditorAssetLibrary.save_loaded_asset(cfg)

assert levels.save_current_level()
unreal.log("UECMP_SCENE " + json.dumps({
    "map":map_path,"poseUECm":[[eye.x,eye.y,eye.z],[target.x,target.y,target.z]],
    "fovV":contract["verticalFov"],"focalLength":focal,"groundRadiusCm":8000,
    "axis":"(x,z,y)*100","nativeCubemapYawDegrees":source_yaw,"nativePresets":["Lumen","PathReference","PathConverged"],
    "pathSamples":64, "pathBounces":8, "outputSize":[1280,720],
}))
