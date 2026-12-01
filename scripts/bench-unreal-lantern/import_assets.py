import hashlib
import json
import pathlib
import struct
import time
import unreal

project = pathlib.Path(unreal.Paths.project_dir()).resolve()
contract = json.loads((project / "Input/contract.json").read_text(encoding="utf-8"))
inputs = project / "Input"
for name, expected in contract["assets"].items():
    assert hashlib.sha256((inputs / name).read_bytes()).hexdigest() == expected, name

raw = (inputs / "Lantern.glb").read_bytes()
length, kind = struct.unpack_from("<II", raw, 12)
assert kind == 0x4E4F534A
gltf = json.loads(raw[20:20 + length])
unreal.log("UECMP_GLTF " + json.dumps({
    "nodes": gltf["nodes"], "meshes": len(gltf["meshes"]),
    "materials": [m.get("name") for m in gltf["materials"]],
}))

def task(file_name, folder):
    item = unreal.AssetImportTask()
    item.set_editor_property("filename", str(inputs / file_name))
    item.set_editor_property("destination_path", folder)
    item.set_editor_property("automated", True)
    item.set_editor_property("replace_existing", True)
    item.set_editor_property("save", True)
    return item

started = time.perf_counter()
imports = [
    task("Lantern.glb", "/Game/Studio/Model"),
    task("studio_small_08_2k.hdr", "/Game/Studio/Environment"),
]
unreal.AssetToolsHelpers.get_asset_tools().import_asset_tasks(imports)
assets = []
for item in imports:
    for obj in item.get_objects():
        row = {"asset": obj.get_path_name(), "class": obj.get_class().get_name()}
        if isinstance(obj, unreal.StaticMesh):
            box = obj.get_bounding_box()
            row["boundsMin"] = [box.min.x, box.min.y, box.min.z]
            row["boundsMax"] = [box.max.x, box.max.y, box.max.z]
        assets.append(row)
report = {
    "engine": unreal.SystemLibrary.get_engine_version(),
    "cpu_only": True, "import_seconds": time.perf_counter() - started,
    "assets": assets,
}
(project / "Logs/import-receipt.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
unreal.log("UECMP_IMPORT " + json.dumps(report))
assert any(item["class"] == "StaticMesh" for item in assets), "Missing Lantern StaticMesh"
assert any(item["class"] == "TextureCube" for item in assets), "HDRI did not import as TextureCube"
