"""Import the validated glTF primitive nodes and courtyard HDRI with NullRHI."""
from pathlib import Path
import json
import re
import unreal

project = Path(unreal.Paths.project_dir())
contract = json.loads((project / "Input/contract.json").read_text())


def import_file(name, destination):
    task = unreal.AssetImportTask()
    for prop, value in {
        "filename": str(project / "Input" / name), "destination_path": destination,
        "automated": True, "replace_existing": True, "save": True,
    }.items():
        task.set_editor_property(prop, value)
    unreal.AssetToolsHelpers.get_asset_tools().import_asset_tasks([task])
    return task.get_objects()


assets = import_file("SponzaPrimitives.gltf", "/Game/Sponza/Geometry")
sky, = [asset for asset in import_file("Courtyard.hdr", "/Game/Sponza/Sky")
        if isinstance(asset, unreal.TextureCube)]
meshes = {}
textures = []
material_instances = set()
for asset in assets:
    if isinstance(asset, unreal.StaticMesh):
        match = re.search(r"SponzaPart\d{3}", asset.get_name())
        assert match and match.group() not in meshes, asset.get_name()
        # Keep the source-resolution geometry used by the browser. Nanite's
        # automatically simplified fallback is a different workload.
        nanite = asset.get_editor_property("nanite_settings")
        if nanite.get_editor_property("enabled"):
            nanite.set_editor_property("enabled", False)
            asset.set_editor_property("nanite_settings", nanite)
            assert unreal.EditorAssetLibrary.save_loaded_asset(asset)
        assert not asset.get_editor_property("nanite_settings").get_editor_property("enabled")
        bounds = asset.get_bounding_box()
        slots = asset.get_editor_property("static_materials")
        assert len(slots) == 1, (asset.get_name(), len(slots))
        material = slots[0].get_editor_property("material_interface")
        assert material
        material_instances.add(material.get_path_name())
        triangles = asset.get_num_triangles(0) if hasattr(asset, "get_num_triangles") else None
        meshes[match.group()] = {
            "asset": asset.get_path_name(),
            "bounds_min_ue_cm": [bounds.min.x, bounds.min.y, bounds.min.z],
            "bounds_max_ue_cm": [bounds.max.x, bounds.max.y, bounds.max.z],
            "material": material.get_path_name(),
            "triangles_if_render_data_available": triangles,
        }
    elif isinstance(asset, unreal.Texture2D):
        textures.append(asset.get_path_name())

assert set(meshes) == {part["name"] for part in contract["parts"]}, len(meshes)
assert len(textures) == contract["source_images"], len(textures)
assert len(material_instances) == contract["materials"], len(material_instances)
lod0_triangles = sum(p["triangles_if_render_data_available"] or 0 for p in meshes.values())
assert lod0_triangles == contract["source_triangles"], lod0_triangles
# The calibrated glTF import maps Aether (x,y,z) meters to Unreal (x,z,y) cm.
lo, hi = contract["scene_bounds_aether_metres"]
for axis, aether_axis in enumerate((0, 2, 1)):
    actual_min = min(part["bounds_min_ue_cm"][axis] for part in meshes.values())
    actual_max = max(part["bounds_max_ue_cm"][axis] for part in meshes.values())
    assert abs(actual_min - 100*lo[aether_axis]) < 0.2, (actual_min, lo[aether_axis])
    assert abs(actual_max - 100*hi[aether_axis]) < 0.2, (actual_max, hi[aether_axis])

receipt = {
    "engine": unreal.SystemLibrary.get_engine_version(), "cpu_only": True,
    "sky": sky.get_path_name(), "meshes": meshes, "textures": textures,
    "material_count": len(material_instances),
}
(project / "Logs/import.json").write_text(json.dumps(receipt, indent=2) + "\n")
unreal.log("AETHER_SPONZA_IMPORT " + json.dumps({
    "meshes": len(meshes), "textures": len(textures), "materials": len(material_instances),
    "triangles_if_render_data_available": sum(p["triangles_if_render_data_available"] or 0 for p in meshes.values()),
    "source_triangles": contract["source_triangles"],
}))
