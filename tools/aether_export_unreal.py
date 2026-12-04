# Run inside Unreal Engine 5 Editor: Tools -> Execute Python Script -> aether_export_unreal.py
# Legally exports the active level actors, exact transforms, lights, cameras, PBR materials,
# Blueprint EdGraph nodes/pins, C++ & shader sources, reference camera views, and glTF (.glb)
# meshes into a canonical `.aetherport` bundle (directory + optional zip) for Aether Studio.

import json
import math
import os
import shutil
import zipfile
import unreal

DRM_SKIP_EXTS = (".uasset", ".umap", ".pak", ".ucas", ".utoc", ".unitypackage", ".assetbundle")

_AETHER_SHADER_MODEL_MAP = {
    "standard_pbr": "StandardPbr",
    "standardpbr": "StandardPbr",
    "subsurface_skin": "SubsurfaceSkin",
    "subsurfaceskin": "SubsurfaceSkin",
    "subsurface_foliage": "SubsurfaceFoliage",
    "subsurfacefoliage": "SubsurfaceFoliage",
    "marschner_hair": "MarschnerHair",
    "marschnerhair": "MarschnerHair",
    "cloth_sheen": "ClothSheen",
    "clothsheen": "ClothSheen",
    "clearcoat": "Clearcoat",
    "water": "Water",
}

_AETHER_LIGHT_KIND_MAP = {
    "directional": "Directional",
    "point": "Point",
    "spot": "Spot",
    "area": "Area",
}


def _safe_name(name):
    cleaned = "".join(ch if (ch.isalnum() or ch in ("_", "-", ".")) else "_" for ch in str(name or "Asset"))
    return cleaned.strip("_") or "Asset"


def _safe_rel_subpath(rel_path):
    parts = []
    for raw in str(rel_path or "").replace("\\", "/").split("/"):
        if not raw or raw in (".", ".."):
            continue
        parts.append(_safe_name(raw))
    return "/".join(parts) if parts else "Asset"


def _unique_rel_path(base_dir, rel_prefix, safe_rel, used_paths):
    norm_rel = f"{rel_prefix}/{safe_rel}".replace("\\", "/")
    if norm_rel not in used_paths and not os.path.exists(os.path.join(base_dir, *safe_rel.split("/"))):
        used_paths.add(norm_rel)
        return norm_rel, safe_rel
    root, ext = os.path.splitext(safe_rel)
    idx = 2
    while True:
        cand = f"{root}_{idx}{ext}"
        cand_norm = f"{rel_prefix}/{cand}".replace("\\", "/")
        if cand_norm not in used_paths and not os.path.exists(os.path.join(base_dir, *cand.split("/"))):
            used_paths.add(cand_norm)
            return cand_norm, cand
        idx += 1


def _strip_bp_suffix(cls_name):
    s = str(cls_name or "")
    return s[:-2] if s.endswith("_C") else s


def _escape_aether_str(s):
    return (
        str(s or "")
        .replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\r", "\\r")
        .replace("\n", "\\n")
        .replace("\t", "\\t")
    )


def _ue_pos_to_aether_meters(loc_xyz):
    # Unreal LH Z-up cm (+X fwd, +Y right, +Z up) -> Aether RH Y-up m (+X right, +Y up, -Z fwd)
    return [float(loc_xyz[1]) * 0.01, float(loc_xyz[2]) * 0.01, -float(loc_xyz[0]) * 0.01]


def _quat_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]


def _ue_rot_deg_to_quat_rh(pitch_deg, yaw_deg, roll_deg):
    # Unreal LH Z-up FRotator: Yaw around +Z -> Aether -Y, Pitch around +Y -> Aether +X, Roll around +X -> Aether -Z.
    # Intrinsic YXZ composition in Aether RH: q_yaw(Y) * q_pitch(X) * q_roll(Z).
    hy = math.radians(-yaw_deg) * 0.5
    hp = math.radians(pitch_deg) * 0.5
    hr = math.radians(-roll_deg) * 0.5
    qy = [0.0, math.sin(hy), 0.0, math.cos(hy)]
    qx = [math.sin(hp), 0.0, 0.0, math.cos(hp)]
    qz = [0.0, 0.0, math.sin(hr), math.cos(hr)]
    return _quat_mul(_quat_mul(qy, qx), qz)


def _get_level_actors():
    try:
        subsys = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
        if subsys is not None:
            return subsys.get_all_level_actors()
    except Exception:
        pass
    return unreal.EditorLevelLibrary.get_all_level_actors()


def _export_static_mesh_glb(static_mesh, assets_dir, exported_map, asset_manifest):
    if static_mesh is None:
        return None
    asset_path = static_mesh.get_path_name()
    if asset_path in exported_map:
        return exported_map[asset_path]

    base_name = _safe_name(static_mesh.get_name())
    used = set(exported_map.values())
    rel_path, safe_rel = _unique_rel_path(assets_dir, "assets", base_name + ".glb", used)
    out_path = os.path.join(assets_dir, *safe_rel.split("/"))

    try:
        options = unreal.GLTFExportOptions()
        options.export_uniform_scale = 0.01  # Unreal cm -> Aether meters
        options.export_preview_mesh = True
        selected_actors = set()
        unreal.GLTFExporter.export_to_gltf(static_mesh, out_path, options, selected_actors)
        exported_map[asset_path] = rel_path
        if rel_path not in asset_manifest:
            asset_manifest.append(rel_path)
        return rel_path
    except Exception as exc:
        unreal.log_warning(f"[Aether Studio] GLTF export skipped for {asset_path}: {exc}")
        return None


def _extract_material(mat_iface, material_cache, next_mat_id_box, scripts_dir, shader_manifest):
    if mat_iface is None:
        return 0
    key = mat_iface.get_path_name()
    if key in material_cache:
        return material_cache[key]["id"]

    albedo = [0.8, 0.8, 0.8]
    metallic = 0.0
    roughness = 0.5
    emission = [0.0, 0.0, 0.0]
    shading_model = "standard_pbr"
    expressions = []

    try:
        if isinstance(mat_iface, unreal.MaterialInstance):
            for vp in mat_iface.vector_parameter_values:
                pname = str(vp.parameter_info.name).lower()
                val = vp.parameter_value
                if "basecolor" in pname or "albedo" in pname or "color" in pname:
                    albedo = [float(val.r), float(val.g), float(val.b)]
                elif "emiss" in pname:
                    emission = [float(val.r), float(val.g), float(val.b)]
            for sp in mat_iface.scalar_parameter_values:
                pname = str(sp.parameter_info.name).lower()
                val = float(sp.parameter_value)
                if "metal" in pname:
                    metallic = max(0.0, min(1.0, val))
                elif "rough" in pname:
                    roughness = max(0.04, min(1.0, val))
        if hasattr(mat_iface, "get_base_material"):
            base_mat = mat_iface.get_base_material()
            if base_mat is not None and hasattr(base_mat, "get_editor_property"):
                sm = str(base_mat.get_editor_property("shading_model")).lower()
                if "subsurface" in sm:
                    shading_model = "subsurface_skin"
                elif "foliage" in sm:
                    shading_model = "subsurface_foliage"
                elif "clearcoat" in sm:
                    shading_model = "clearcoat"
                elif "hair" in sm:
                    shading_model = "marschner_hair"
                elif "cloth" in sm:
                    shading_model = "cloth_sheen"
                try:
                    for expr in getattr(base_mat, "expressions", []) or []:
                        expressions.append(expr.get_class().get_name())
                except Exception:
                    pass
    except Exception:
        pass

    mat_id = next_mat_id_box[0]
    next_mat_id_box[0] += 1
    mat_name = mat_iface.get_name()
    mat_record = {
        "id": mat_id,
        "name": mat_name,
        "shader": f"Unreal/{shading_model}",
        "shading_model": shading_model,
        "albedo": albedo,
        "metallic": metallic,
        "roughness": roughness,
        "emission": emission,
        "alpha_cutoff": 0.5,
        "double_sided": False,
        "textures": {},
        "expressions": expressions,
    }
    material_cache[key] = mat_record

    rel_mat, mat_rel_sub = _unique_rel_path(
        scripts_dir, "scripts", f"mat_{_safe_name(mat_name)}.json", set(shader_manifest)
    )
    with open(os.path.join(scripts_dir, *mat_rel_sub.split("/")), "w", encoding="utf-8") as mf:
        json.dump(mat_record, mf, indent=2)
    if rel_mat not in shader_manifest:
        shader_manifest.append(rel_mat)
    return mat_id


def _dump_blueprint_graph(actor_or_class, cls_name, scripts_dir, script_manifest):
    nodes_out = []
    edges_out = []
    try:
        bp_obj = getattr(actor_or_class, "get_class", lambda: None)()
        generated_by = getattr(bp_obj, "class_generated_by", None) if bp_obj else None
        if generated_by is not None and isinstance(generated_by, unreal.Blueprint):
            graphs = list(getattr(generated_by, "ubergraph_pages", []) or [])
            for graph in graphs:
                for node in getattr(graph, "nodes", []) or []:
                    node_title = str(getattr(node, "node_comment", "") or node.get_class().get_name())
                    node_id = str(node.get_name())
                    pins_out = []
                    for pin in getattr(node, "pins", []) or []:
                        pin_name = str(getattr(pin, "pin_name", "pin"))
                        pins_out.append(pin_name)
                        for linked in getattr(pin, "linked_to", []) or []:
                            owning = getattr(linked, "get_owning_node", lambda: None)()
                            if owning is not None:
                                edges_out.append({"from": node_id, "to": str(owning.get_name()), "pin": pin_name})
                    nodes_out.append({"id": node_id, "title": node_title, "pins": pins_out})
    except Exception:
        pass

    bp_name = _strip_bp_suffix(cls_name)
    dump_file = f"{_safe_name(bp_name)}_bp.json"
    dump_payload = {
        "class_name": bp_name,
        "source_lang": "unreal_bp",
        "nodes": nodes_out,
        "edges": edges_out,
    }
    rel_bp = "scripts/" + dump_file
    if rel_bp not in script_manifest:
        with open(os.path.join(scripts_dir, dump_file), "w", encoding="utf-8") as bf:
            json.dump(dump_payload, bf, indent=2)
        script_manifest.append(rel_bp)
    return dump_payload


def _copy_source_and_shaders(project_dir, scripts_dir, shaders_dir, script_manifest, shader_manifest, skipped_drm):
    used_scripts = set(script_manifest)
    used_shaders = set(shader_manifest)
    for sub in ("Source", "Shaders"):
        root_sub = os.path.join(project_dir, sub)
        if not os.path.isdir(root_sub):
            continue
        for dirpath, _, filenames in os.walk(root_sub):
            for fname in sorted(filenames):
                full = os.path.join(dirpath, fname)
                lower = fname.lower()
                if lower.endswith(DRM_SKIP_EXTS):
                    skipped_drm.append(full)
                    continue
                rel_from_sub = os.path.relpath(full, root_sub)
                safe_sub = _safe_rel_subpath(rel_from_sub)
                if lower.endswith((".h", ".hpp", ".cpp")):
                    rel, unique_sub = _unique_rel_path(scripts_dir, "scripts", safe_sub, used_scripts)
                    dst = os.path.join(scripts_dir, *unique_sub.split("/"))
                    os.makedirs(os.path.dirname(dst), exist_ok=True)
                    shutil.copy2(full, dst)
                    if rel not in script_manifest:
                        script_manifest.append(rel)
                elif lower.endswith((".usf", ".ush", ".hlsl", ".wgsl")):
                    rel, unique_sub = _unique_rel_path(shaders_dir, "shaders", safe_sub, used_shaders)
                    dst = os.path.join(shaders_dir, *unique_sub.split("/"))
                    os.makedirs(os.path.dirname(dst), exist_ok=True)
                    shutil.copy2(full, dst)
                    if rel not in shader_manifest:
                        shader_manifest.append(rel)
                    if rel not in script_manifest:
                        script_manifest.append(rel)


def _capture_reference_view(camera_out, reference_dir, reference_manifest):
    if camera_out is not None:
        loc_rh = _ue_pos_to_aether_meters(camera_out["location"])
        cam_path = os.path.join(reference_dir, "camera.json")
        with open(cam_path, "w", encoding="utf-8") as cf:
            json.dump(
                {
                    "eye": loc_rh,
                    "yaw": camera_out.get("yaw", 0.0),
                    "fovy_deg": camera_out.get("fovy_deg", 55.0),
                },
                cf,
                indent=2,
            )
        reference_manifest.append("reference/camera.json")
    try:
        ref_png = os.path.join(reference_dir, "reference.png")
        if hasattr(unreal, "AutomationLibrary") and hasattr(unreal.AutomationLibrary, "take_high_res_screenshot"):
            unreal.AutomationLibrary.take_high_res_screenshot(512, 288, ref_png)
            if os.path.isfile(ref_png):
                reference_manifest.append("reference/reference.png")
    except Exception as exc:
        unreal.log_warning(f"[Aether Studio] Reference screenshot hook skipped: {exc}")


def _write_aether_scene_v1(project_name, actors_rh, lights_rh, materials, camera_rh):
    lines = []
    has_cam = camera_rh is not None
    cam_eid = len(actors_rh) + len(lights_rh) + 1 if has_cam else None
    next_ent = len(actors_rh) + len(lights_rh) + (1 if has_cam else 0) + 1
    next_mat = len(materials) + 1
    active_cam_str = str(cam_eid) if cam_eid is not None else "none"
    lines.append(
        f'aether_scene v1 "{_escape_aether_str(project_name)}" next_entity_id={next_ent} next_material_id={next_mat} active_camera={active_cam_str}'
    )
    lines.append("weather {")
    lines.append('  preset = "clear"')
    lines.append("  time_of_day_hour = 14")
    lines.append("}")
    for mat in materials:
        c = mat["albedo"]
        e = mat["emission"]
        sm_raw = str(mat.get("shading_model", "standard_pbr")).lower()
        sm_pascal = _AETHER_SHADER_MODEL_MAP.get(sm_raw, "StandardPbr")
        lines.append(f'material {mat["id"]} "{_escape_aether_str(mat["name"])}" {{')
        lines.append('  preset = "custom"')
        lines.append(f"  shader_model = {sm_pascal}")
        lines.append(f"  base_color = [{c[0]:.4f}, {c[1]:.4f}, {c[2]:.4f}, 1]")
        lines.append(f'  metallic = {mat["metallic"]:.4f}')
        lines.append(f'  roughness = {mat["roughness"]:.4f}')
        lines.append(f"  emissive = [{e[0]:.4f}, {e[1]:.4f}, {e[2]:.4f}]")
        lines.append("}")

    eid = 1
    for act in actors_rh:
        t = act["pos_rh"]
        q = act["quat_rh"]
        s = act["scale"]
        lines.append(f'entity {eid} "{_escape_aether_str(act["name"])}" {{')
        lines.append("  parent = none")
        lines.append("  visible = true")
        lines.append(f"  t = [{t[0]:.4f}, {t[1]:.4f}, {t[2]:.4f}]")
        lines.append(f"  r = [{q[0]:.4f}, {q[1]:.4f}, {q[2]:.4f}, {q[3]:.4f}]")
        lines.append(f"  s = [{s[0]:.4f}, {s[1]:.4f}, {s[2]:.4f}]")
        if act.get("mat_id"):
            lines.append(f'  material = {act["mat_id"]}')
        if act.get("mesh_hint"):
            lines.append("  mesh {")
            lines.append(f'    asset_path = "{_escape_aether_str(act["mesh_hint"])}"')
            lines.append("  }")
        if act.get("scripts"):
            lines.append("  script {")
            lines.append(f'    script_id = "{_escape_aether_str(act["scripts"][0])}"')
            lines.append("    enabled = true")
            lines.append("  }")
        lines.append("}")
        eid += 1

    for lgt in lights_rh:
        t = lgt["pos_rh"]
        c = lgt["color"]
        lk_raw = str(lgt.get("kind", "point")).lower()
        lk_pascal = _AETHER_LIGHT_KIND_MAP.get(lk_raw, "Point")
        lines.append(f'entity {eid} "{_escape_aether_str(lgt["name"])}" {{')
        lines.append("  parent = none")
        lines.append("  visible = true")
        lines.append(f"  t = [{t[0]:.4f}, {t[1]:.4f}, {t[2]:.4f}]")
        lines.append("  r = [0, 0, 0, 1]")
        lines.append("  s = [1, 1, 1]")
        lines.append("  light {")
        lines.append(f"    kind = {lk_pascal}")
        lines.append(f"    color = [{c[0]:.4f}, {c[1]:.4f}, {c[2]:.4f}]")
        lines.append(f'    intensity = {lgt["intensity_aether"]:.4f}')
        lines.append(f'    radius = {lgt["radius_m"]:.4f}')
        lines.append(f'    cast_shadows = {"true" if lgt["cast_shadows"] else "false"}')
        lines.append("  }")
        lines.append("}")
        eid += 1

    if camera_rh is not None:
        t = _ue_pos_to_aether_meters(camera_rh["location"])
        lines.append(f'entity {eid} "MainCamera" {{')
        lines.append("  parent = none")
        lines.append("  visible = true")
        lines.append(f"  t = [{t[0]:.4f}, {t[1]:.4f}, {t[2]:.4f}]")
        lines.append("  camera {")
        lines.append(f'    fov_deg = {camera_rh.get("fovy_deg", 55.0):.2f}')
        lines.append("    is_primary = true")
        lines.append("  }")
        lines.append("}")

    return "\n".join(lines) + "\n"


def export_active_level_to_aether(output_dir=None, create_zip=True):
    project_dir = unreal.Paths.project_dir()
    project_name = os.path.basename(os.path.normpath(project_dir)) or "UnrealProject"
    if output_dir is None:
        output_dir = os.path.join(project_dir, "AetherExport")

    bundle_dir = (
        output_dir
        if str(output_dir).lower().endswith(".aetherport")
        else os.path.join(output_dir, f"{_safe_name(project_name)}.aetherport")
    )
    assets_dir = os.path.join(bundle_dir, "assets")
    scripts_dir = os.path.join(bundle_dir, "scripts")
    shaders_dir = os.path.join(bundle_dir, "shaders")
    reference_dir = os.path.join(bundle_dir, "reference")
    parity_dir = os.path.join(bundle_dir, "parity")
    for d in (assets_dir, scripts_dir, shaders_dir, reference_dir, parity_dir):
        os.makedirs(d, exist_ok=True)

    actors_out = []
    actors_rh = []
    lights_out = []
    lights_rh = []
    blueprints_out = []
    material_cache = {}
    next_mat_id_box = [1]
    exported_meshes = {}
    asset_manifest = []
    script_manifest = []
    shader_manifest = []
    reference_manifest = []
    skipped_drm = []
    camera_out = None

    for actor in _get_level_actors():
        if actor is None:
            continue
        cls = actor.get_class()
        cls_name = cls.get_name() if cls else "Actor"
        label = actor.get_actor_label()
        loc = actor.get_actor_location()
        rot = actor.get_actor_rotation()
        scale = actor.get_actor_scale3d()

        lower_cls = cls_name.lower()
        if "worldsettings" in lower_cls or "brush" in lower_cls or "navmesh" in lower_cls:
            continue

        # Capture primary camera or PlayerStart
        if ("camera" in lower_cls or "playerstart" in lower_cls) and camera_out is None:
            camera_out = {
                "location": [float(loc.x), float(loc.y), float(loc.z)],
                "yaw": float(-rot.yaw * 0.017453292519943295),
                "fovy_deg": 55.0,
            }
            if "camera" in lower_cls:
                continue

        # Capture local and directional lights
        light_comp = actor.get_component_by_class(unreal.LightComponent)
        if light_comp is not None:
            lkind = "point"
            if isinstance(light_comp, unreal.DirectionalLightComponent):
                lkind = "directional"
            elif isinstance(light_comp, unreal.SpotLightComponent):
                lkind = "spot"
            lcol = light_comp.get_editor_property("light_color")
            intensity = float(light_comp.get_editor_property("intensity"))
            radius = 1200.0
            if hasattr(light_comp, "get_editor_property"):
                try:
                    radius = float(light_comp.get_editor_property("attenuation_radius"))
                except Exception:
                    pass
            color_norm = [float(lcol.r) / 255.0, float(lcol.g) / 255.0, float(lcol.b) / 255.0]
            cast_shadows = bool(light_comp.get_editor_property("cast_shadows"))
            lights_out.append({
                "name": label,
                "kind": lkind,
                "location": [float(loc.x), float(loc.y), float(loc.z)],
                "color": color_norm,
                "intensity": intensity,
                "attenuation_radius": radius,
                "cast_shadows": cast_shadows,
            })
            lights_rh.append({
                "name": label,
                "kind": lkind,
                "pos_rh": _ue_pos_to_aether_meters([loc.x, loc.y, loc.z]),
                "color": color_norm,
                "intensity_aether": intensity * 0.004 if intensity > 100.0 else intensity,
                "radius_m": max(1.0, radius * 0.01),
                "cast_shadows": cast_shadows,
            })
            continue

        # Capture StaticMesh + Materials
        mesh_rel = None
        first_mat_id = 0
        sm_comp = actor.get_component_by_class(unreal.StaticMeshComponent)
        if sm_comp is not None:
            sm = sm_comp.static_mesh
            mesh_rel = _export_static_mesh_glb(sm, assets_dir, exported_meshes, asset_manifest)
            for slot_idx in range(sm_comp.get_num_materials()):
                mid = _extract_material(
                    sm_comp.get_material(slot_idx),
                    material_cache,
                    next_mat_id_box,
                    scripts_dir,
                    shader_manifest,
                )
                if first_mat_id == 0 and mid > 0:
                    first_mat_id = mid

        # Capture Blueprint Actor class summary + EdGraph dump
        if cls_name.endswith("_C") or "BP_" in cls_name:
            comp_names = [c.get_class().get_name() for c in actor.get_components_by_class(unreal.ActorComponent)]
            bp_dump = _dump_blueprint_graph(actor, cls_name, scripts_dir, script_manifest)
            blueprints_out.append({
                "class_name": _strip_bp_suffix(cls_name),
                "source_file": cls.get_path_name(),
                "parent_class": cls.get_super_class().get_name() if cls.get_super_class() else "AActor",
                "detected_patterns": sorted(set(comp_names)),
                "nodes": bp_dump.get("nodes", []),
                "edges": bp_dump.get("edges", []),
            })

        actors_out.append({
            "name": label,
            "source_type": cls_name,
            "location": [float(loc.x), float(loc.y), float(loc.z)],
            "rotation_deg": {"pitch": float(rot.pitch), "yaw": float(rot.yaw), "roll": float(rot.roll)},
            "scale": [float(scale.x), float(scale.y), float(scale.z)],
            "mesh_hint": mesh_rel,
            "scripts": [cls_name] if cls_name.endswith("_C") else [],
        })
        actors_rh.append({
            "name": label,
            "pos_rh": _ue_pos_to_aether_meters([loc.x, loc.y, loc.z]),
            "quat_rh": _ue_rot_deg_to_quat_rh(rot.pitch, rot.yaw, rot.roll),
            "scale": [float(scale.y), float(scale.z), float(scale.x)],
            "mesh_hint": mesh_rel,
            "mat_id": first_mat_id,
            "scripts": [cls_name] if cls_name.endswith("_C") else [],
        })

    _copy_source_and_shaders(project_dir, scripts_dir, shaders_dir, script_manifest, shader_manifest, skipped_drm)
    _capture_reference_view(camera_out, reference_dir, reference_manifest)

    materials_list = list(material_cache.values())
    payload = {
        "engine": "unreal",
        "coordinate_space": "unreal_cm",
        "project_name": project_name,
        "camera": camera_out,
        "actors": actors_out,
        "lights": lights_out,
        "materials": materials_list,
        "blueprints": blueprints_out,
    }

    bundle_json = os.path.join(bundle_dir, "aether_unreal_export.json")
    with open(bundle_json, "w", encoding="utf-8") as fh:
        json.dump(payload, fh, indent=2)

    if os.path.abspath(output_dir) != os.path.abspath(bundle_dir):
        os.makedirs(output_dir, exist_ok=True)
        with open(os.path.join(output_dir, "aether_unreal_export.json"), "w", encoding="utf-8") as fh:
            json.dump(payload, fh, indent=2)

    scene_aether = _write_aether_scene_v1(project_name, actors_rh, lights_rh, materials_list, camera_out)
    with open(os.path.join(bundle_dir, "scene.aether"), "w", encoding="utf-8") as sf:
        sf.write(scene_aether)

    manifest = {
        "format": "aetherport.v1",
        "source_engine": "unreal",
        "coordinate_space": "unreal_cm",
        "scale_to_meters": 0.01,
        "project_name": project_name,
        "scene": "scene.aether",
        "companion_json": "aether_unreal_export.json",
        "assets": asset_manifest,
        "scripts": script_manifest,
        "shaders": shader_manifest,
        "reference": reference_manifest,
        "skipped_drm_packages": skipped_drm,
        "parity_report": "parity/parity_report.json",
    }
    with open(os.path.join(bundle_dir, "manifest.json"), "w", encoding="utf-8") as mf:
        json.dump(manifest, mf, indent=2)

    if create_zip:
        zip_path = bundle_dir + ".zip"
        with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for dirpath, _, filenames in os.walk(bundle_dir):
                for fname in sorted(filenames):
                    full = os.path.join(dirpath, fname)
                    rel = os.path.relpath(full, bundle_dir).replace("\\", "/")
                    zf.write(full, arcname=rel)

    unreal.log(
        f"[Aether Studio] Unreal .aetherport export complete: {bundle_dir} "
        f"({len(actors_out)} actors, {len(lights_out)} lights, "
        f"{len(material_cache)} materials, {len(exported_meshes)} glTF meshes, "
        f"{len(blueprints_out)} Blueprints)"
    )
    return bundle_dir


if __name__ == "__main__":
    export_active_level_to_aether()
