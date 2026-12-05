#!/usr/bin/env python3
"""Generate the Aether Engine Synthetic Coliseum Test Rig & Clips using Blender 5.2.

Creates under `assets/synthetic_coliseum_rig/` (using the Mixamo 52-bone skeleton convention):
  1. Synthetic_Coliseum_Rig.fbx         - Synthetic 52-bone sculpted test mannequin + Idle action
  2. Synthetic_Coliseum_Rifle.fbx       - Multi-part tactical assault rifle static mesh
  3. 11 synthetic 52-bone binary FBX animation clips (30 fps):
       Idle.fbx, Walk.fbx, Run.fbx, Strafe_Left.fbx, Strafe_Right.fbx,
       Turn_Left_90.fbx, Turn_Right_90.fbx, Jump_Air.fbx, Land_Recover.fbx,
       Rifle_Aim_Idle.fbx, Hit_Reaction.fbx
  4. synthetic_coliseum_rig.json          - Exact Aether Y-up skeleton, mesh, weights & all 11 clips
  5. synthetic_coliseum_choreography.json - 480-frame (16.0s @ 30 fps) showcase choreography

Usage:
  blender -b --factory-startup -noaudio --python scripts/generate_synthetic_coliseum_rig.py
"""
from __future__ import annotations

import json
import math
import os
from typing import Callable, Dict, List, Optional, Tuple

import bmesh
import bpy
from mathutils import Euler, Matrix, Quaternion, Vector

FPS = 30
EXPECTED_BONE_COUNT = 52
FBX_BINARY_MAGIC = b"Kaydara FBX Binary  \x00"

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
DEFAULT_OUT_DIR = os.path.normpath(
    os.path.join(SCRIPT_DIR, "..", "assets", "synthetic_coliseum_rig")
)

# Proper rotation matrix from Blender Z-up (+X left, -Y front, +Z up)
# to Aether Y-up (+X left, +Y up, +Z front), det = +1 (no winding flip).
M_B2A = Matrix((
    (1.0,  0.0, 0.0, 0.0),
    (0.0,  0.0, 1.0, 0.0),
    (0.0, -1.0, 0.0, 0.0),
    (0.0,  0.0, 0.0, 1.0),
))
M_A2B = M_B2A.transposed()


def _finite(val: float, default: float = 0.0) -> float:
    return val if math.isfinite(val) else default


def _clamp(v: float, lo: float, hi: float) -> float:
    return lo if v < lo else (hi if v > hi else v)


def _smoothstep(u: float) -> float:
    u = _clamp(u, 0.0, 1.0)
    return u * u * (3.0 - 2.0 * u)


def _lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def _lerp_vec3(a: List[float], b: List[float], t: float) -> List[float]:
    return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]


# ---------------------------------------------------------------------------
# 1. Exact 52-Bone Mixamo Skeleton Specification (Blender Z-up, meters)
#    Character faces -Y, Left is +X, Right is -X, Up is +Z.
# ---------------------------------------------------------------------------

BoneSpec = Tuple[
    str,
    Optional[str],
    Tuple[float, float, float],
    Tuple[float, float, float],
    Tuple[float, float, float],
    bool,
]


def _build_bone_specs() -> List[BoneSpec]:
    specs: List[BoneSpec] = [
        # --- 22 Core Body Bones ---
        ("mixamorig:Hips", None, (0.0, 0.0, 0.96), (0.0, 0.0, 1.06), (0.0, -1.0, 0.0), False),
        ("mixamorig:Spine", "mixamorig:Hips", (0.0, 0.0, 1.06), (0.0, 0.0, 1.18), (0.0, -1.0, 0.0), True),
        ("mixamorig:Spine1", "mixamorig:Spine", (0.0, 0.0, 1.18), (0.0, 0.0, 1.31), (0.0, -1.0, 0.0), True),
        ("mixamorig:Spine2", "mixamorig:Spine1", (0.0, 0.0, 1.31), (0.0, 0.0, 1.46), (0.0, -1.0, 0.0), True),
        ("mixamorig:Neck", "mixamorig:Spine2", (0.0, 0.0, 1.46), (0.0, 0.0, 1.56), (0.0, -1.0, 0.0), True),
        ("mixamorig:Head", "mixamorig:Neck", (0.0, 0.0, 1.56), (0.0, 0.0, 1.78), (0.0, -1.0, 0.0), True),
        # Left Arm (+X, T-pose, local +Z = world +Z)
        ("mixamorig:LeftShoulder", "mixamorig:Spine2", (0.05, 0.0, 1.42), (0.18, 0.0, 1.44), (0.0, 0.0, 1.0), False),
        ("mixamorig:LeftArm", "mixamorig:LeftShoulder", (0.18, 0.0, 1.44), (0.46, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        ("mixamorig:LeftForeArm", "mixamorig:LeftArm", (0.46, 0.0, 1.44), (0.72, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        ("mixamorig:LeftHand", "mixamorig:LeftForeArm", (0.72, 0.0, 1.44), (0.81, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        # Right Arm (-X, T-pose, local +Z = world +Z)
        ("mixamorig:RightShoulder", "mixamorig:Spine2", (-0.05, 0.0, 1.42), (-0.18, 0.0, 1.44), (0.0, 0.0, 1.0), False),
        ("mixamorig:RightArm", "mixamorig:RightShoulder", (-0.18, 0.0, 1.44), (-0.46, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        ("mixamorig:RightForeArm", "mixamorig:RightArm", (-0.46, 0.0, 1.44), (-0.72, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        ("mixamorig:RightHand", "mixamorig:RightForeArm", (-0.72, 0.0, 1.44), (-0.81, 0.0, 1.44), (0.0, 0.0, 1.0), True),
        # Left Leg (+X, local +Z = world -Y forward)
        ("mixamorig:LeftUpLeg", "mixamorig:Hips", (0.10, 0.0, 0.94), (0.10, 0.0, 0.51), (0.0, -1.0, 0.0), False),
        ("mixamorig:LeftLeg", "mixamorig:LeftUpLeg", (0.10, 0.0, 0.51), (0.10, 0.01, 0.09), (0.0, -1.0, 0.0), True),
        ("mixamorig:LeftFoot", "mixamorig:LeftLeg", (0.10, 0.01, 0.09), (0.10, -0.11, 0.02), (0.0, 0.0, 1.0), True),
        ("mixamorig:LeftToeBase", "mixamorig:LeftFoot", (0.10, -0.11, 0.02), (0.10, -0.19, 0.02), (0.0, 0.0, 1.0), True),
        # Right Leg (-X, local +Z = world -Y forward)
        ("mixamorig:RightUpLeg", "mixamorig:Hips", (-0.10, 0.0, 0.94), (-0.10, 0.0, 0.51), (0.0, -1.0, 0.0), False),
        ("mixamorig:RightLeg", "mixamorig:RightUpLeg", (-0.10, 0.0, 0.51), (-0.10, 0.01, 0.09), (0.0, -1.0, 0.0), True),
        ("mixamorig:RightFoot", "mixamorig:RightLeg", (-0.10, 0.01, 0.09), (-0.10, -0.11, 0.02), (0.0, 0.0, 1.0), True),
        ("mixamorig:RightToeBase", "mixamorig:RightFoot", (-0.10, -0.11, 0.02), (-0.10, -0.19, 0.02), (0.0, 0.0, 1.0), True),
    ]

    # --- 30 Real Mixamo Finger Bones (15 Left + 15 Right) ---
    finger_chains: Dict[str, List[Tuple[float, float, float]]] = {
        "Thumb": [
            (0.745, -0.028, 1.432),
            (0.772, -0.048, 1.425),
            (0.798, -0.062, 1.422),
            (0.820, -0.072, 1.420),
        ],
        "Index": [
            (0.805, -0.030, 1.442),
            (0.837, -0.030, 1.442),
            (0.861, -0.030, 1.442),
            (0.881, -0.030, 1.442),
        ],
        "Middle": [
            (0.808, -0.010, 1.443),
            (0.843, -0.010, 1.443),
            (0.869, -0.010, 1.443),
            (0.891, -0.010, 1.443),
        ],
        "Ring": [
            (0.805, 0.010, 1.442),
            (0.837, 0.010, 1.442),
            (0.861, 0.010, 1.442),
            (0.881, 0.010, 1.442),
        ],
        "Pinky": [
            (0.800, 0.029, 1.440),
            (0.826, 0.029, 1.440),
            (0.846, 0.029, 1.440),
            (0.863, 0.029, 1.440),
        ],
    }

    for side, sign in (("Left", 1.0), ("Right", -1.0)):
        hand_parent = f"mixamorig:{side}Hand"
        for finger_name, pts in finger_chains.items():
            for seg in range(3):
                bname = f"mixamorig:{side}Hand{finger_name}{seg + 1}"
                parent = hand_parent if seg == 0 else f"mixamorig:{side}Hand{finger_name}{seg}"
                p0 = pts[seg]
                p1 = pts[seg + 1]
                head = (p0[0] * sign, p0[1], p0[2])
                tail = (p1[0] * sign, p1[1], p1[2])
                specs.append((bname, parent, head, tail, (0.0, 0.0, 1.0), seg > 0))

    assert len(specs) == EXPECTED_BONE_COUNT
    return specs


def create_mixamo_armature(scene: bpy.types.Scene) -> Tuple[bpy.types.Object, List[BoneSpec]]:
    specs = _build_bone_specs()
    arm_data = bpy.data.armatures.new("ColiseumArmature")
    arm_obj = bpy.data.objects.new("Armature", arm_data)
    scene.collection.objects.link(arm_obj)

    bpy.context.view_layer.objects.active = arm_obj
    arm_obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")

    edit_bones = arm_data.edit_bones
    created: Dict[str, bpy.types.EditBone] = {}
    for name, parent_name, head, tail, roll_vec, use_connect in specs:
        eb = edit_bones.new(name)
        eb.head = Vector(head)
        eb.tail = Vector(tail)
        assert (eb.tail - eb.head).length > 1e-3, f"Bone '{name}' has near-zero length"
        eb.use_deform = True
        eb.align_roll(Vector(roll_vec))
        if parent_name is not None:
            eb.parent = created[parent_name]
            eb.use_connect = use_connect
        created[name] = eb

    bpy.ops.object.mode_set(mode="OBJECT")

    for pb in arm_obj.pose.bones:
        pb.rotation_mode = "XYZ"

    assert len(arm_data.bones) == EXPECTED_BONE_COUNT
    assert all(b.use_deform for b in arm_data.bones)
    return arm_obj, specs


# ---------------------------------------------------------------------------
# 2. High-Craft Sculpted Tactical Coliseum Arena Fighter (`ColiseumHeroMesh`)
# ---------------------------------------------------------------------------


def _make_pbr_material(
    name: str,
    base_color: Tuple[float, float, float, float],
    metallic: float,
    roughness: float,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if bsdf is None:
        bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
        out = next((n for n in nt.nodes if n.type == "OUTPUT_MATERIAL"), None)
        if out is None:
            out = nt.nodes.new("ShaderNodeOutputMaterial")
        nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Base Color"].default_value = base_color
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    return mat


def _add_lofted_capsule(
    bm: bmesh.types.BMesh,
    deform_layer: Optional[bmesh.types.BMLayerItem],
    vg_index: Dict[str, int],
    rings: List[Tuple[Vector, float, float, Dict[str, float]]],
    segments: int = 16,
    axis_u: Optional[Vector] = None,
    axis_v: Optional[Vector] = None,
    cap_start: bool = True,
    cap_end: bool = True,
    cap_scale: float = 0.30,
) -> None:
    """Create a smooth closed lofted tube/capsule with per-ring bone weights."""
    assert len(rings) >= 2
    p_first = rings[0][0]
    p_last = rings[-1][0]
    tangent = p_last - p_first
    if tangent.length < 1e-6:
        tangent = Vector((0.0, 0.0, 1.0))
    else:
        tangent.normalize()

    if axis_u is None or axis_v is None:
        ref = Vector((0.0, 1.0, 0.0)) if abs(tangent.y) < 0.9 else Vector((1.0, 0.0, 0.0))
        u = tangent.cross(ref).normalized()
        v = tangent.cross(u).normalized()
    else:
        u = axis_u.normalized()
        v = axis_v.normalized()

    ring_verts: List[List[bmesh.types.BMVert]] = []
    for center, rx, ry, weights in rings:
        verts: List[bmesh.types.BMVert] = []
        for i in range(segments):
            ang = 2.0 * math.pi * i / segments
            pos = center + u * (rx * math.cos(ang)) + v * (ry * math.sin(ang))
            vert = bm.verts.new(pos)
            if deform_layer is not None:
                for bname, w in weights.items():
                    if w > 1e-5:
                        vert[deform_layer][vg_index[bname]] = w
            verts.append(vert)
        ring_verts.append(verts)

    for r in range(len(ring_verts) - 1):
        r0 = ring_verts[r]
        r1 = ring_verts[r + 1]
        for i in range(segments):
            j = (i + 1) % segments
            try:
                f = bm.faces.new((r0[i], r0[j], r1[j], r1[i]))
                f.smooth = True
            except ValueError:
                pass

    if cap_start:
        c0, rx0, ry0, w0 = rings[0]
        cap_v = bm.verts.new(c0 - tangent * (cap_scale * min(rx0, ry0)))
        if deform_layer is not None:
            for bname, w in w0.items():
                if w > 1e-5:
                    cap_v[deform_layer][vg_index[bname]] = w
        r0 = ring_verts[0]
        for i in range(segments):
            j = (i + 1) % segments
            try:
                f = bm.faces.new((cap_v, r0[j], r0[i]))
                f.smooth = True
            except ValueError:
                pass

    if cap_end:
        c1, rx1, ry1, w1 = rings[-1]
        cap_v = bm.verts.new(c1 + tangent * (cap_scale * min(rx1, ry1)))
        if deform_layer is not None:
            for bname, w in w1.items():
                if w > 1e-5:
                    cap_v[deform_layer][vg_index[bname]] = w
        r1 = ring_verts[-1]
        for i in range(segments):
            j = (i + 1) % segments
            try:
                f = bm.faces.new((cap_v, r1[i], r1[j]))
                f.smooth = True
            except ValueError:
                pass


def _add_weighted_box(
    bm: bmesh.types.BMesh,
    deform_layer: Optional[bmesh.types.BMLayerItem],
    vg_index: Dict[str, int],
    center: Vector,
    size: Tuple[float, float, float],
    weights: Dict[str, float],
    bevel_width: float = 0.0,
    rot_euler: Optional[Tuple[float, float, float]] = None,
    smooth: bool = True,
) -> List[bmesh.types.BMVert]:
    """Create an oriented beveled box weighted to the given bone(s)."""
    rot_m = Euler(rot_euler, "XYZ").to_matrix().to_4x4() if rot_euler else Matrix.Identity(4)
    mat = Matrix.Translation(center) @ rot_m @ Matrix.Diagonal((size[0], size[1], size[2], 1.0))
    ret = bmesh.ops.create_cube(bm, size=1.0, matrix=mat)
    verts = ret["verts"]
    if bevel_width > 0.0:
        edges = list({e for v in verts for e in v.link_edges})
        bev = bmesh.ops.bevel(
            bm,
            geom=edges,
            offset=bevel_width,
            segments=2,
            affect="EDGES",
            clamp_overlap=True,
        )
        all_verts = list(set(verts) | set(bev.get("verts", [])))
    else:
        all_verts = verts

    valid_verts: List[bmesh.types.BMVert] = []
    for v in all_verts:
        if not v.is_valid:
            continue
        valid_verts.append(v)
        if deform_layer is not None:
            for bname, w in weights.items():
                if w > 1e-5:
                    v[deform_layer][vg_index[bname]] = w
        for f in v.link_faces:
            f.smooth = smooth
    return valid_verts


def _add_limb_segment(
    bm: bmesh.types.BMesh,
    deform_layer: bmesh.types.BMLayerItem,
    vg_index: Dict[str, int],
    p0: Vector,
    p1: Vector,
    r0: Tuple[float, float],
    r1: Tuple[float, float],
    bone_name: str,
    parent_bone: Optional[str],
    child_bone: Optional[str],
    segments: int = 12,
    bulge_amt: float = 0.09,
) -> None:
    """Create a smooth tapered limb segment with joint blend weights at ends."""
    rings: List[Tuple[Vector, float, float, Dict[str, float]]] = []
    fractions = [0.0, 0.16, 0.36, 0.56, 0.80, 1.0]
    for t in fractions:
        pos = p0.lerp(p1, t)
        rx = r0[0] * (1.0 - t) + r1[0] * t
        ry = r0[1] * (1.0 - t) + r1[1] * t
        bulge = 1.0 + bulge_amt * math.sin(math.pi * t)
        rx *= bulge
        ry *= bulge
        if t < 0.15 and parent_bone is not None:
            w = {bone_name: 0.65, parent_bone: 0.35}
        elif t > 0.85 and child_bone is not None:
            w = {bone_name: 0.65, child_bone: 0.35}
        else:
            w = {bone_name: 1.0}
        rings.append((pos, rx, ry, w))

    _add_lofted_capsule(bm, deform_layer, vg_index, rings, segments=segments)


def _assign_box_uvs(bm: bmesh.types.BMesh) -> None:
    uv_layer = bm.loops.layers.uv.verify()
    for face in bm.faces:
        n = face.normal
        ax, ay, az = abs(n.x), abs(n.y), abs(n.z)
        for loop in face.loops:
            co = loop.vert.co
            if az >= ax and az >= ay:
                u, v = co.x * 0.5 + 0.5, co.y * 0.5 + 0.5
            elif ax >= ay:
                u, v = co.y * 0.5 + 0.5, co.z * 0.5
            else:
                u, v = co.x * 0.5 + 0.5, co.z * 0.5
            loop[uv_layer].uv = (u, v)


def create_coliseum_hero_mesh(
    scene: bpy.types.Scene,
    arm_obj: bpy.types.Object,
    specs: List[BoneSpec],
) -> bpy.types.Object:
    mesh_data = bpy.data.meshes.new("ColiseumHeroMeshData")
    mesh_obj = bpy.data.objects.new("ColiseumHeroMesh", mesh_data)
    scene.collection.objects.link(mesh_obj)

    vg_index: Dict[str, int] = {}
    bone_map: Dict[str, Tuple[Vector, Vector]] = {}
    for idx, (bname, _, head, tail, _, _) in enumerate(specs):
        mesh_obj.vertex_groups.new(name=bname)
        vg_index[bname] = idx
        bone_map[bname] = (Vector(head), Vector(tail))

    bm = bmesh.new()
    deform_layer = bm.verts.layers.deform.verify()

    # 1. 20-Segment Smooth Anatomical Torso (Pelvis -> Waist -> Ribcage -> Chest -> Collar)
    torso_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, 0.004, 0.87)), 0.138, 0.098, {"mixamorig:Hips": 1.0}),
        (Vector((0.0, 0.000, 0.94)), 0.156, 0.112, {"mixamorig:Hips": 0.92, "mixamorig:Spine": 0.08}),
        (Vector((0.0, 0.000, 1.02)), 0.144, 0.104, {"mixamorig:Hips": 0.45, "mixamorig:Spine": 0.55}),
        (Vector((0.0, -0.002, 1.10)), 0.136, 0.098, {"mixamorig:Spine": 0.85, "mixamorig:Spine1": 0.15}),
        (Vector((0.0, -0.004, 1.19)), 0.152, 0.108, {"mixamorig:Spine": 0.25, "mixamorig:Spine1": 0.75}),
        (Vector((0.0, -0.008, 1.29)), 0.178, 0.122, {"mixamorig:Spine1": 0.60, "mixamorig:Spine2": 0.40}),
        (Vector((0.0, -0.010, 1.38)), 0.194, 0.128, {"mixamorig:Spine2": 0.92, "mixamorig:Spine1": 0.08}),
        (Vector((0.0, -0.004, 1.45)), 0.148, 0.102, {"mixamorig:Spine2": 0.85, "mixamorig:Neck": 0.15}),
    ]
    _add_lofted_capsule(
        bm,
        deform_layer,
        vg_index,
        torso_rings,
        segments=20,
        axis_u=Vector((1.0, 0.0, 0.0)),
        axis_v=Vector((0.0, 1.0, 0.0)),
    )

    # Distinct Armored Chestplate (sculpted front cuirass + dorsal spine plate)
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.115, 1.335)),
        size=(0.255, 0.052, 0.185),
        weights={"mixamorig:Spine2": 0.82, "mixamorig:Spine1": 0.18},
        bevel_width=0.016,
    )
    # Upper sternum collar guard
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.102, 1.430)),
        size=(0.175, 0.042, 0.055),
        weights={"mixamorig:Spine2": 0.90, "mixamorig:Neck": 0.10},
        bevel_width=0.010,
    )
    # Abdominal armor plates
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.098, 1.185)),
        size=(0.195, 0.036, 0.105),
        weights={"mixamorig:Spine1": 0.70, "mixamorig:Spine": 0.30},
        bevel_width=0.010,
    )
    # Dorsal backplate
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, 0.112, 1.320)),
        size=(0.220, 0.046, 0.210),
        weights={"mixamorig:Spine2": 0.75, "mixamorig:Spine1": 0.25},
        bevel_width=0.014,
    )
    # Tactical Waist Belt + Front Buckle + Hip Pouches
    belt_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, 0.0, 0.985)), 0.158, 0.118, {"mixamorig:Hips": 0.75, "mixamorig:Spine": 0.25}),
        (Vector((0.0, 0.0, 1.035)), 0.156, 0.116, {"mixamorig:Hips": 0.55, "mixamorig:Spine": 0.45}),
    ]
    _add_lofted_capsule(
        bm, deform_layer, vg_index, belt_rings, segments=20,
        axis_u=Vector((1.0, 0.0, 0.0)), axis_v=Vector((0.0, 1.0, 0.0)),
        cap_start=False, cap_end=False,
    )
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.118, 1.010)),
        size=(0.072, 0.024, 0.056),
        weights={"mixamorig:Hips": 0.70, "mixamorig:Spine": 0.30},
        bevel_width=0.006,
    )
    for sign in (1.0, -1.0):
        _add_weighted_box(
            bm, deform_layer, vg_index,
            center=Vector((sign * 0.160, -0.025, 1.005)),
            size=(0.036, 0.085, 0.070),
            weights={"mixamorig:Hips": 0.80, "mixamorig:Spine": 0.20},
            bevel_width=0.008,
        )

    # 2. Articulated Neck
    neck_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, 0.0, 1.45)), 0.064, 0.064, {"mixamorig:Spine2": 0.40, "mixamorig:Neck": 0.60}),
        (Vector((0.0, 0.0, 1.51)), 0.055, 0.056, {"mixamorig:Neck": 0.90, "mixamorig:Head": 0.10}),
        (Vector((0.0, 0.0, 1.57)), 0.058, 0.058, {"mixamorig:Neck": 0.35, "mixamorig:Head": 0.65}),
    ]
    _add_lofted_capsule(
        bm, deform_layer, vg_index, neck_rings, segments=14,
        axis_u=Vector((1.0, 0.0, 0.0)), axis_v=Vector((0.0, 1.0, 0.0)),
    )

    # 3. Sculpted Tactical Helmet + Prominent Forward-Facing Visor Ridge
    head_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, -0.005, 1.560)), 0.072, 0.084, {"mixamorig:Head": 0.90, "mixamorig:Neck": 0.10}),
        (Vector((0.0, -0.010, 1.615)), 0.090, 0.108, {"mixamorig:Head": 1.0}),
        (Vector((0.0, -0.008, 1.685)), 0.094, 0.112, {"mixamorig:Head": 1.0}),
        (Vector((0.0, 0.002, 1.745)), 0.074, 0.088, {"mixamorig:Head": 1.0}),
        (Vector((0.0, 0.006, 1.772)), 0.038, 0.046, {"mixamorig:Head": 1.0}),
    ]
    _add_lofted_capsule(
        bm, deform_layer, vg_index, head_rings, segments=16,
        axis_u=Vector((1.0, 0.0, 0.0)), axis_v=Vector((0.0, 1.0, 0.0)),
        cap_scale=0.18,
    )
    # Forward-facing tactical visor ridge (-Y)
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.105, 1.675)),
        size=(0.152, 0.048, 0.052),
        weights={"mixamorig:Head": 1.0},
        bevel_width=0.011,
    )
    # Brow sun-shield ridge above visor (unmistakable forward silhouette)
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.116, 1.708)),
        size=(0.140, 0.045, 0.018),
        weights={"mixamorig:Head": 1.0},
        bevel_width=0.005,
    )
    # Chin guard
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.092, 1.612)),
        size=(0.105, 0.042, 0.048),
        weights={"mixamorig:Head": 1.0},
        bevel_width=0.010,
    )
    # Top helmet crest
    _add_weighted_box(
        bm, deform_layer, vg_index,
        center=Vector((0.0, -0.005, 1.762)),
        size=(0.036, 0.145, 0.028),
        weights={"mixamorig:Head": 1.0},
        bevel_width=0.008,
    )

    # 4. Left & Right Pauldrons, Upper Arms, Elbows, Forearms, Palms, 30 Fingers
    for side, sign in (("Left", 1.0), ("Right", -1.0)):
        sh_name = f"mixamorig:{side}Shoulder"
        arm_name = f"mixamorig:{side}Arm"
        fa_name = f"mixamorig:{side}ForeArm"
        hand_name = f"mixamorig:{side}Hand"

        sh_h, sh_t = bone_map[sh_name]
        arm_h, arm_t = bone_map[arm_name]
        fa_h, fa_t = bone_map[fa_name]
        hand_h, hand_t = bone_map[hand_name]

        # Deltoid inner capsule
        _add_limb_segment(
            bm, deform_layer, vg_index,
            sh_h + Vector((sign * 0.05, 0.0, 0.0)),
            sh_t + Vector((sign * 0.04, 0.0, 0.0)),
            (0.068, 0.064), (0.064, 0.060),
            sh_name, "mixamorig:Spine2", arm_name, segments=12,
        )
        # Sculpted Shoulder Pauldron Armor Cap
        _add_weighted_box(
            bm, deform_layer, vg_index,
            center=Vector((sign * 0.215, 0.0, 1.462)),
            size=(0.118, 0.132, 0.082),
            weights={sh_name: 0.65, arm_name: 0.35},
            bevel_width=0.018,
            rot_euler=(0.0, sign * 0.18, 0.0),
        )
        # Upper Arm
        _add_limb_segment(
            bm, deform_layer, vg_index,
            arm_h, arm_t,
            (0.058, 0.056), (0.046, 0.045),
            arm_name, sh_name, fa_name, segments=12,
        )
        # Articulated Elbow Pad
        _add_weighted_box(
            bm, deform_layer, vg_index,
            center=arm_t + Vector((0.0, 0.022, 0.0)),
            size=(0.062, 0.042, 0.062),
            weights={arm_name: 0.50, fa_name: 0.50},
            bevel_width=0.012,
        )
        # Forearm + Vambrace
        _add_limb_segment(
            bm, deform_layer, vg_index,
            fa_h, fa_t,
            (0.048, 0.046), (0.035, 0.033),
            fa_name, arm_name, hand_name, segments=12,
        )
        # Palm
        palm_center = hand_h.lerp(hand_t, 0.5)
        _add_weighted_box(
            bm, deform_layer, vg_index,
            center=palm_center,
            size=(0.088, 0.078, 0.028),
            weights={hand_name: 0.90, fa_name: 0.10},
            bevel_width=0.006,
        )

        # All 15 finger segments on this hand
        finger_radii = {
            "Thumb": 0.011,
            "Index": 0.009,
            "Middle": 0.0095,
            "Ring": 0.009,
            "Pinky": 0.008,
        }
        for fname, rad in finger_radii.items():
            for seg in range(3):
                bname = f"mixamorig:{side}Hand{fname}{seg + 1}"
                p_bone = hand_name if seg == 0 else f"mixamorig:{side}Hand{fname}{seg}"
                c_bone = f"mixamorig:{side}Hand{fname}{seg + 2}" if seg < 2 else None
                fh, ft = bone_map[bname]
                r_start = rad * (1.0 - 0.12 * seg)
                r_end = rad * (1.0 - 0.12 * (seg + 1))
                _add_limb_segment(
                    bm, deform_layer, vg_index,
                    fh, ft,
                    (r_start, r_start), (r_end, r_end),
                    bname, p_bone, c_bone, segments=6, bulge_amt=0.04,
                )

    # 5. Left & Right Thighs, Knees, Shins, and Flat-Soled Combat Boots (z = 0.000)
    for side in ("Left", "Right"):
        ul_name = f"mixamorig:{side}UpLeg"
        lg_name = f"mixamorig:{side}Leg"
        ft_name = f"mixamorig:{side}Foot"
        tb_name = f"mixamorig:{side}ToeBase"

        ul_h, ul_t = bone_map[ul_name]
        lg_h, lg_t = bone_map[lg_name]
        ft_h, _ = bone_map[ft_name]
        tb_h, _ = bone_map[tb_name]

        # Thigh
        _add_limb_segment(
            bm, deform_layer, vg_index,
            ul_h, ul_t,
            (0.088, 0.086), (0.063, 0.063),
            ul_name, "mixamorig:Hips", lg_name, segments=14,
        )
        # Sculpted Knee Armor Guard
        _add_weighted_box(
            bm, deform_layer, vg_index,
            center=ul_t + Vector((0.0, -0.056, 0.005)),
            size=(0.082, 0.036, 0.086),
            weights={ul_name: 0.45, lg_name: 0.55},
            bevel_width=0.012,
        )
        # Shin / Calf
        _add_limb_segment(
            bm, deform_layer, vg_index,
            lg_h, lg_t,
            (0.062, 0.062), (0.045, 0.047),
            lg_name, ul_name, ft_name, segments=14,
        )
        # Combat Boot Heel / Instep (bottom cleanly at z = 0.000)
        boot_verts = _add_weighted_box(
            bm, deform_layer, vg_index,
            center=Vector((ft_h.x, -0.042, 0.045)),
            size=(0.098, 0.148, 0.090),
            weights={ft_name: 0.88, lg_name: 0.12},
            bevel_width=0.012,
        )
        # Flatten bottom sole vertices to exact z = 0.000
        for v in boot_verts:
            if v.co.z < 0.014:
                v.co.z = 0.0

        # Combat Boot Toe Cap (bottom cleanly at z = 0.000)
        toe_verts = _add_weighted_box(
            bm, deform_layer, vg_index,
            center=Vector((tb_h.x, -0.148, 0.029)),
            size=(0.094, 0.092, 0.058),
            weights={tb_name: 0.88, ft_name: 0.12},
            bevel_width=0.010,
        )
        for v in toe_verts:
            if v.co.z < 0.012:
                v.co.z = 0.0

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    _assign_box_uvs(bm)

    # Verify boot sole grounding and height
    min_z = min(v.co.z for v in bm.verts)
    max_z = max(v.co.z for v in bm.verts)
    assert abs(min_z) < 1e-4, f"Expected boot soles at z=0.000, got min_z={min_z:.6f}"
    assert 1.74 <= max_z <= 1.82, f"Expected height ~1.78m, got max_z={max_z:.4f}"

    bm.to_mesh(mesh_data)
    bm.free()
    mesh_data.update()

    # Slate-titanium PBR armor material
    mat = _make_pbr_material(
        "ColiseumTitaniumArmor",
        base_color=(0.24, 0.28, 0.34, 1.0),
        metallic=0.58,
        roughness=0.36,
    )
    mesh_data.materials.append(mat)

    mesh_obj.parent = arm_obj
    mod = mesh_obj.modifiers.new(name="Armature", type="ARMATURE")
    mod.object = arm_obj
    mod.use_vertex_groups = True

    bpy.ops.object.select_all(action="DESELECT")
    mesh_obj.select_set(True)
    bpy.context.view_layer.objects.active = mesh_obj
    bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
    bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)

    return mesh_obj


# ---------------------------------------------------------------------------
# 3. Tactical Assault Rifle Static Mesh (`Synthetic_Coliseum_Rifle.fbx`)
#    Pistol grip origin at (0, 0, 0), barrel pointing forward (-Y in Blender / +Z in Aether),
#    total length ~ 0.82 m (y in [-0.56, +0.26]).
# ---------------------------------------------------------------------------


def create_coliseum_rifle_mesh(scene: bpy.types.Scene) -> bpy.types.Object:
    mesh_data = bpy.data.meshes.new("ColiseumRifleMeshData")
    rifle_obj = bpy.data.objects.new("ColiseumRifle", mesh_data)
    scene.collection.objects.link(rifle_obj)

    bm = bmesh.new()
    empty_vg: Dict[str, int] = {}

    # 1. Pistol Grip (centered at origin (0, 0, 0), angled slightly back)
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, 0.012, -0.025)),
        size=(0.032, 0.046, 0.115),
        weights={},
        bevel_width=0.005,
        rot_euler=(0.28, 0.0, 0.0),
    )
    # Trigger guard
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.042, 0.012)),
        size=(0.020, 0.068, 0.010),
        weights={},
        bevel_width=0.002,
    )

    # 2. Lower & Upper Receiver
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.075, 0.055)),
        size=(0.046, 0.250, 0.068),
        weights={},
        bevel_width=0.006,
    )
    # Upper rail spine
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.155, 0.095)),
        size=(0.028, 0.420, 0.016),
        weights={},
        bevel_width=0.003,
    )

    # 3. Handguard / Shroud (forward along -Y)
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.295, 0.060)),
        size=(0.048, 0.230, 0.056),
        weights={},
        bevel_width=0.008,
    )
    # Barrel (cylindrical loft along -Y from y=-0.38 to y=-0.54)
    barrel_rings = [
        (Vector((0.0, -0.380, 0.064)), 0.012, 0.012, {}),
        (Vector((0.0, -0.530, 0.064)), 0.011, 0.011, {}),
    ]
    _add_lofted_capsule(
        bm, None, empty_vg, barrel_rings, segments=12,
        axis_u=Vector((1.0, 0.0, 0.0)), axis_v=Vector((0.0, 0.0, 1.0)),
        cap_scale=0.1,
    )
    # Muzzle brake (tip at y = -0.560)
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.542, 0.064)),
        size=(0.024, 0.036, 0.024),
        weights={},
        bevel_width=0.004,
    )

    # 4. Buttstock (extending to y = +0.260 -> total length = 0.820 m)
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, 0.140, 0.058)),
        size=(0.036, 0.210, 0.042),
        weights={},
        bevel_width=0.006,
    )
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, 0.235, 0.024)),
        size=(0.040, 0.050, 0.120),
        weights={},
        bevel_width=0.006,
    )

    # 5. Angled Magazine (forward of trigger)
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.142, -0.058)),
        size=(0.028, 0.062, 0.165),
        weights={},
        bevel_width=0.005,
        rot_euler=(-0.18, 0.0, 0.0),
    )

    # 6. Top Tactical Optic Sight
    _add_weighted_box(
        bm, None, empty_vg,
        center=Vector((0.0, -0.095, 0.128)),
        size=(0.038, 0.115, 0.046),
        weights={},
        bevel_width=0.006,
    )
    optic_lens_rings = [
        (Vector((0.0, -0.035, 0.130)), 0.018, 0.018, {}),
        (Vector((0.0, -0.155, 0.130)), 0.020, 0.020, {}),
    ]
    _add_lofted_capsule(
        bm, None, empty_vg, optic_lens_rings, segments=12,
        axis_u=Vector((1.0, 0.0, 0.0)), axis_v=Vector((0.0, 0.0, 1.0)),
        cap_scale=0.1,
    )

    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    _assign_box_uvs(bm)

    min_y = min(v.co.y for v in bm.verts)
    max_y = max(v.co.y for v in bm.verts)
    length = max_y - min_y
    assert 0.78 <= length <= 0.86, f"Expected rifle length ~0.82m, got {length:.3f}m"

    bm.to_mesh(mesh_data)
    bm.free()
    mesh_data.update()

    mat = _make_pbr_material(
        "ColiseumRifleGunmetal",
        base_color=(0.11, 0.12, 0.14, 1.0),
        metallic=0.78,
        roughness=0.34,
    )
    mesh_data.materials.append(mat)
    return rifle_obj


# ---------------------------------------------------------------------------
# 4. Analytic 2-Bone IK & Pose Authoring Helpers
# ---------------------------------------------------------------------------


def _reset_pose(arm_obj: bpy.types.Object) -> None:
    for pb in arm_obj.pose.bones:
        pb.location = (0.0, 0.0, 0.0)
        pb.rotation_euler = (0.0, 0.0, 0.0)
        pb.scale = (1.0, 1.0, 1.0)


def _set_rot(
    arm_obj: bpy.types.Object,
    bone_name: str,
    rx: float = 0.0,
    ry: float = 0.0,
    rz: float = 0.0,
) -> None:
    pb = arm_obj.pose.bones[bone_name]
    pb.rotation_euler = (rx, ry, rz)


def _set_loc(
    arm_obj: bpy.types.Object,
    bone_name: str,
    lx: float = 0.0,
    ly: float = 0.0,
    lz: float = 0.0,
) -> None:
    pb = arm_obj.pose.bones[bone_name]
    pb.location = (lx, ly, lz)


def _basis_from_y_and_z(y_axis: Vector, z_hint: Vector) -> Matrix:
    """Build a right-handed 3x3 rotation matrix with local +Y = y_axis and local +Z near z_hint."""
    y = y_axis.normalized()
    z = z_hint - y * z_hint.dot(y)
    if z.length < 1e-5:
        alt = Vector((0.0, 0.0, 1.0)) if abs(y.z) < 0.9 else Vector((1.0, 0.0, 0.0))
        z = alt - y * alt.dot(y)
    z.normalize()
    x = y.cross(z).normalized()
    z = x.cross(y).normalized()
    # Columns are x, y, z
    return Matrix((
        (x.x, y.x, z.x),
        (x.y, y.y, z.y),
        (x.z, y.z, z.z),
    ))


def _set_bone_world_rotation(
    arm_obj: bpy.types.Object,
    bone_name: str,
    desired_world_rot: Matrix,
    parent_world_rot: Optional[Matrix] = None,
) -> Matrix:
    """Set pb.rotation_euler so the bone achieves desired_world_rot (3x3) in armature space."""
    pb = arm_obj.pose.bones[bone_name]
    b = pb.bone
    r_rest = b.matrix_local.to_3x3()
    if b.parent is None:
        r_basis = r_rest.transposed() @ desired_world_rot
    else:
        p_rest = b.parent.matrix_local.to_3x3()
        p_world = parent_world_rot if parent_world_rot is not None else pb.parent.matrix.to_3x3()
        r_local_rest = p_rest.transposed() @ r_rest
        r_basis = (p_world @ r_local_rest).transposed() @ desired_world_rot
    pb.rotation_euler = r_basis.to_euler("XYZ")
    return desired_world_rot


def _solve_two_bone_ik(
    arm_obj: bpy.types.Object,
    upper_name: str,
    lower_name: str,
    target_pos: Vector,
    pole_dir: Vector,
) -> Tuple[Vector, Matrix]:
    """Analytic 2-bone IK in armature space; sets upper & lower bone rotations and returns (end_pos, lower_world_rot)."""
    upper_pb = arm_obj.pose.bones[upper_name]
    lower_pb = arm_obj.pose.bones[lower_name]
    parent_pb = upper_pb.parent

    # Compute upper bone world head position from current parent matrix
    p_world_mat = parent_pb.matrix
    p_rest_mat = parent_pb.bone.matrix_local
    u_rest_mat = upper_pb.bone.matrix_local
    upper_head_world = (p_world_mat @ (p_rest_mat.inverted() @ u_rest_mat)).translation

    l1 = upper_pb.bone.length
    l2 = lower_pb.bone.length

    to_target = target_pos - upper_head_world
    dist = to_target.length
    max_reach = l1 + l2 - 0.0025
    min_reach = abs(l1 - l2) + 0.05
    if dist < 1e-5:
        direction = Vector((0.0, 0.0, -1.0))
        dist = min_reach
    else:
        direction = to_target / dist
        dist = _clamp(dist, min_reach, max_reach)

    pole = pole_dir - direction * pole_dir.dot(direction)
    if pole.length < 1e-5:
        pole = Vector((0.0, -1.0, 0.0))
    else:
        pole.normalize()

    a = (l1 * l1 + dist * dist - l2 * l2) / (2.0 * dist)
    h = math.sqrt(max(0.0, l1 * l1 - a * a))
    mid_pos = upper_head_world + direction * a + pole * h
    end_pos = upper_head_world + direction * dist

    upper_y = (mid_pos - upper_head_world).normalized()
    lower_y = (end_pos - mid_pos).normalized()

    upper_rot = _basis_from_y_and_z(upper_y, pole)
    lower_rot = _basis_from_y_and_z(lower_y, pole)

    _set_bone_world_rotation(arm_obj, upper_name, upper_rot, p_world_mat.to_3x3())
    _set_bone_world_rotation(arm_obj, lower_name, lower_rot, upper_rot)
    return end_pos, lower_rot


def _solve_leg_ik(
    arm_obj: bpy.types.Object,
    side: str,
    ankle_target: Vector,
    foot_pitch: float = 0.0,
    foot_yaw: float = 0.0,
    toe_pitch: float = 0.0,
    knee_out_x: float = 0.14,
) -> None:
    """Solve 2-bone leg IK + flat/pitched foot orientation in armature space."""
    sign = 1.0 if side == "Left" else -1.0
    ul_name = f"mixamorig:{side}UpLeg"
    lg_name = f"mixamorig:{side}Leg"
    ft_name = f"mixamorig:{side}Foot"
    tb_name = f"mixamorig:{side}ToeBase"

    # Knee pole faces forward (-Y) and slightly outward (+sign * X) to guarantee zero knee collision
    cy, sy = math.cos(foot_yaw), math.sin(foot_yaw)
    pole_dir = Vector((sign * knee_out_x * cy - sy, -cy - sign * knee_out_x * sy, 0.0)).normalized()
    _, lower_rot = _solve_two_bone_ik(arm_obj, ul_name, lg_name, ankle_target, pole_dir)

    # Foot bone in rest points along (0, -0.12, -0.07) normalized, with +Z up
    rest_dir = Vector((0.0, -0.12, -0.07)).normalized()
    # Apply foot pitch (positive pitches toes up / heel strike, negative pitches toes down / push-off)
    # and foot_yaw around world Z
    rot_pitch = Matrix.Rotation(-foot_pitch, 3, "X")
    rot_yaw = Matrix.Rotation(foot_yaw, 3, "Z")
    foot_y = (rot_yaw @ rot_pitch @ rest_dir).normalized()
    foot_z = (rot_yaw @ rot_pitch @ Vector((0.0, 0.0, 1.0))).normalized()
    foot_world_rot = _basis_from_y_and_z(foot_y, foot_z)
    _set_bone_world_rotation(arm_obj, ft_name, foot_world_rot, lower_rot)
    _set_rot(arm_obj, tb_name, rx=toe_pitch)


def _solve_arm_ik(
    arm_obj: bpy.types.Object,
    side: str,
    hand_target: Vector,
    elbow_pole: Vector,
    hand_rot: Tuple[float, float, float] = (0.0, 0.0, 0.0),
) -> None:
    """Solve 2-bone arm IK (Arm + ForeArm) so hands reach rifle/targets cleanly with elbows clear of torso."""
    arm_name = f"mixamorig:{side}Arm"
    fa_name = f"mixamorig:{side}ForeArm"
    hand_name = f"mixamorig:{side}Hand"
    _solve_two_bone_ik(arm_obj, arm_name, fa_name, hand_target, elbow_pole)
    _set_rot(arm_obj, hand_name, rx=hand_rot[0], ry=hand_rot[1], rz=hand_rot[2])


def _curl_fingers(
    arm_obj: bpy.types.Object,
    side: str,
    curl_amount: float,
    thumb_curl: float = 0.35,
) -> None:
    for fname in ("Index", "Middle", "Ring", "Pinky"):
        for seg, mult in ((1, 0.8), (2, 1.0), (3, 0.7)):
            _set_rot(arm_obj, f"mixamorig:{side}Hand{fname}{seg}", rx=-curl_amount * mult)
    sign = 1.0 if side == "Left" else -1.0
    for seg, mult in ((1, 0.6), (2, 0.8), (3, 0.6)):
        _set_rot(
            arm_obj,
            f"mixamorig:{side}HandThumb{seg}",
            rx=-thumb_curl * mult * 0.5,
            rz=-sign * thumb_curl * mult * 0.5,
        )


def _update_pose(arm_obj: bpy.types.Object) -> None:
    bpy.context.view_layer.update()


# ---------------------------------------------------------------------------
# 5. All 11 Coliseum Animation Pose Functions (Zero Clipping, Zero Foot Slide)
# ---------------------------------------------------------------------------


def _pose_idle(arm: bpy.types.Object, u: float) -> None:
    """Idle (2.0s loop): armed tactical breathing & subtle weight shift, feet rock-solid."""
    t = 2.0 * math.pi * u
    breath = math.sin(t)
    sway = math.sin(t + 0.5)

    _set_loc(arm, "mixamorig:Hips", lx=0.012 * sway, ly=-0.022 - 0.004 * math.cos(2.0 * t), lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.03, ry=0.025 * sway, rz=-0.018 * sway)

    _set_rot(arm, "mixamorig:Spine", rx=0.02 - 0.014 * breath, rz=0.012 * sway)
    _set_rot(arm, "mixamorig:Spine1", rx=-0.022 * breath)
    _set_rot(arm, "mixamorig:Spine2", rx=-0.028 * breath, ry=-0.02 * sway)
    _set_rot(arm, "mixamorig:Neck", rx=0.02 + 0.014 * breath)
    _set_rot(arm, "mixamorig:Head", rx=0.018 * breath, ry=0.045 * math.sin(t - 0.4))

    # Relaxed tactical guard arms kept cleanly outside torso
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.04 + 0.02 * breath)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.16 + 0.03 * breath, rz=-0.16)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.34 - 0.02 * breath)
    _set_rot(arm, "mixamorig:LeftHand", rx=-0.05)

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.04 + 0.02 * breath)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.16 + 0.03 * breath, rz=0.16)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.34 + 0.02 * breath)
    _set_rot(arm, "mixamorig:RightHand", rx=-0.05)

    _update_pose(arm)
    # Planted feet at exact z = 0.090 (boot sole z = 0.000)
    _solve_leg_ik(arm, "Left", Vector((0.125, -0.02, 0.090)), foot_pitch=0.0, foot_yaw=0.06)
    _solve_leg_ik(arm, "Right", Vector((-0.125, 0.02, 0.090)), foot_pitch=0.0, foot_yaw=-0.06)

    _curl_fingers(arm, "Left", 0.35, 0.28)
    _curl_fingers(arm, "Right", 0.40, 0.30)


def _eval_gait_foot(
    phase_u: float,
    stance_frac: float,
    vel_mps: float,
    cycle_s: float,
    lift_height: float,
    heel_strike_pitch: float,
    toe_off_pitch: float,
) -> Tuple[float, float, float, float]:
    """Return (y_blender, z_ankle, foot_pitch, toe_pitch) with exact -v*dt planted stance."""
    # In Blender, forward is -Y. Planted foot moves backward (+Y) at +vel_mps * dt.
    stance_travel = vel_mps * cycle_s * stance_frac
    y_front = -0.5 * stance_travel
    y_back = +0.5 * stance_travel

    p = phase_u % 1.0
    if p < stance_frac:
        s = p / stance_frac  # 0 at heel strike -> 1 at toe push-off
        y = _lerp(y_front, y_back, s)
        # Heel strike settles quickly into flat sole, then rolls onto toe at end
        if s < 0.14:
            k = 1.0 - s / 0.14
            z = 0.090 + 0.012 * k
            fp = heel_strike_pitch * k
            tp = 0.0
        elif s > 0.80:
            k = (s - 0.80) / 0.20
            z = 0.090 + 0.022 * k
            fp = -toe_off_pitch * k
            tp = 0.36 * k
        else:
            z = 0.090
            fp = 0.0
            tp = 0.0
        return y, z, fp, tp
    else:
        s = (p - stance_frac) / (1.0 - stance_frac)  # 0 at toe-off -> 1 at next heel strike
        y = _lerp(y_back, y_front, _smoothstep(s))
        arc = math.sin(math.pi * s)
        z = 0.090 + lift_height * (arc ** 1.15)
        fp = _lerp(-toe_off_pitch, heel_strike_pitch, _smoothstep(s))
        tp = 0.25 * max(0.0, 1.0 - 2.2 * s)
        return y, z, fp, tp


def _pose_walk(arm: bpy.types.Object, u: float) -> None:
    """Walk (1.0s loop, 1.6 m/s): exact planted foot velocity -1.6 m/s, zero slide."""
    phase = 2.0 * math.pi * u
    hip_bob = -0.024 * math.cos(2.0 * phase) - 0.040
    hip_sway = 0.026 * math.sin(phase)

    _set_loc(arm, "mixamorig:Hips", lx=hip_sway, ly=hip_bob, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.05, ry=0.07 * math.sin(phase), rz=-0.035 * math.sin(phase))

    _set_rot(arm, "mixamorig:Spine", rx=0.04, ry=-0.045 * math.sin(phase), rz=0.02 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine1", rx=0.03, ry=-0.04 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine2", rx=0.02, ry=-0.035 * math.sin(phase))
    _set_rot(arm, "mixamorig:Neck", rx=-0.03, ry=0.03 * math.sin(phase))
    _set_rot(arm, "mixamorig:Head", rx=-0.02, ry=0.025 * math.sin(phase))

    # Opposite arm swing kept clear of torso
    l_swing = -math.sin(phase)
    r_swing = math.sin(phase)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.03, rz=-0.04 * l_swing)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.16, rz=-(0.36 * l_swing + 0.12))
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-(0.32 + 0.24 * max(0.0, l_swing)))

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.03, rz=0.04 * r_swing)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.16, rz=(0.36 * r_swing + 0.12))
    _set_rot(arm, "mixamorig:RightForeArm", rz=(0.32 + 0.24 * max(0.0, r_swing)))

    _update_pose(arm)

    # Stance fraction 0.52 -> stance travel = 1.6 * 1.0 * 0.52 = 0.832 m (±0.416 m)
    # Wait: leg reach from z=0.90 is ~0.83 m; ±0.38 m gives comfortable bent knees!
    # Using stance_frac = 0.46 -> 1.6 * 1.0 * 0.46 = 0.736 m (±0.368 m) -> exact 1.6 m/s!
    ly, lz, lfp, ltp = _eval_gait_foot(u, 0.46, 1.6, 1.0, 0.12, 0.24, 0.28)
    ry, rz, rfp, rtp = _eval_gait_foot(u + 0.5, 0.46, 1.6, 1.0, 0.12, 0.24, 0.28)

    _solve_leg_ik(arm, "Left", Vector((0.115, ly, lz)), foot_pitch=lfp, toe_pitch=ltp)
    _solve_leg_ik(arm, "Right", Vector((-0.115, ry, rz)), foot_pitch=rfp, toe_pitch=rtp)

    _curl_fingers(arm, "Left", 0.35, 0.30)
    _curl_fingers(arm, "Right", 0.35, 0.30)


def _pose_run(arm: bpy.types.Object, u: float) -> None:
    """Run (0.8s loop, 4.8 m/s): athletic forward lean, two-peak knee bend, bent-elbow drive."""
    phase = 2.0 * math.pi * u
    # Double-frequency vertical bounce with slight flight lift
    hip_bob = -0.055 * math.cos(2.0 * phase) - 0.055
    hip_sway = 0.022 * math.sin(phase)

    _set_loc(arm, "mixamorig:Hips", lx=hip_sway, ly=hip_bob, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.14, ry=0.10 * math.sin(phase), rz=-0.045 * math.sin(phase))

    # Athletic forward lean + counter-twist
    _set_rot(arm, "mixamorig:Spine", rx=0.11, ry=-0.07 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine1", rx=0.09, ry=-0.06 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine2", rx=0.06, ry=-0.05 * math.sin(phase))
    _set_rot(arm, "mixamorig:Neck", rx=-0.12, ry=0.06 * math.sin(phase))
    _set_rot(arm, "mixamorig:Head", rx=-0.10, ry=0.06 * math.sin(phase))

    # Bent-elbow athletic arm drive (kept clear of ribcage)
    l_swing = -math.sin(phase)
    r_swing = math.sin(phase)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.02, rz=-0.06 * l_swing)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.08, ry=0.12, rz=-(0.62 * l_swing + 0.14))
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-(1.18 + 0.25 * max(0.0, l_swing)))

    _set_rot(arm, "mixamorig:RightShoulder", rx=0.02, rz=0.06 * r_swing)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.08, ry=-0.12, rz=(0.62 * r_swing + 0.14))
    _set_rot(arm, "mixamorig:RightForeArm", rz=(1.18 + 0.25 * max(0.0, r_swing)))

    _update_pose(arm)

    # Stance fraction 0.22 at 4.8 m/s over 0.8s -> stance travel = 4.8 * 0.8 * 0.22 = 0.845 m (±0.422 m)
    ly, lz, lfp, ltp = _eval_gait_foot(u, 0.22, 4.8, 0.8, 0.26, 0.18, 0.38)
    ry, rz, rfp, rtp = _eval_gait_foot(u + 0.5, 0.22, 4.8, 0.8, 0.26, 0.18, 0.38)

    _solve_leg_ik(arm, "Left", Vector((0.115, ly, lz)), foot_pitch=lfp, toe_pitch=ltp)
    _solve_leg_ik(arm, "Right", Vector((-0.115, ry, rz)), foot_pitch=rfp, toe_pitch=rtp)

    _curl_fingers(arm, "Left", 0.78, 0.55)
    _curl_fingers(arm, "Right", 0.78, 0.55)


def _pose_strafe(arm: bpy.types.Object, u: float, vel_x: float) -> None:
    """Lateral athletic strafe (0.933s loop, ±2.2 m/s X) with ZERO leg crossing/clipping.

    Uses a crisp 2-beat athletic lateral shuffle per cycle (each step = 0.4667s)
    so feet remain cleanly separated on their own sides (Left >= +0.05, Right <= -0.05)
    while planted stance foot moves at exact -vel_x * dt!
    """
    cycle_s = 28.0 / 30.0
    # 2 lateral steps per 28-frame cycle -> step_s = 0.4667s
    step_s = cycle_s * 0.5
    step_u = (2.0 * u) % 1.0
    phase = 2.0 * math.pi * step_u

    dir_sign = 1.0 if vel_x > 0.0 else -1.0  # +1 for Strafe_Right (+X), -1 for Strafe_Left (-X)
    stance_frac = 0.42
    # Stance travel per step = |2.2| * 0.4667 * 0.42 = 0.431 m
    travel = abs(vel_x) * step_s * stance_frac

    # Low athletic crouch for lateral agility
    hip_bob = -0.085 - 0.022 * math.cos(2.0 * phase)
    hip_lat = 0.025 * math.sin(phase)
    _set_loc(arm, "mixamorig:Hips", lx=hip_lat, ly=hip_bob, lz=0.0)
    # Slight lean into strafe direction
    _set_rot(arm, "mixamorig:Hips", rx=0.08, ry=0.0, rz=-0.06 * dir_sign)

    # Torso stays facing forward (-Y), slight counter-lean for balance
    _set_rot(arm, "mixamorig:Spine", rx=0.06, rz=0.03 * dir_sign)
    _set_rot(arm, "mixamorig:Spine1", rx=0.05, rz=0.02 * dir_sign)
    _set_rot(arm, "mixamorig:Spine2", rx=0.04)
    _set_rot(arm, "mixamorig:Neck", rx=-0.05)
    _set_rot(arm, "mixamorig:Head", rx=-0.05)

    # Tactical combat ready arms clear of torso
    arm_bob = 0.03 * math.sin(2.0 * phase)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.02)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.02 + arm_bob, rz=-0.38)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.88)

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.02)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.02 + arm_bob, rz=0.38)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.88)

    _update_pose(arm)

    # Lead leg leads in dir_sign; trail leg pushes off on opposite side.
    # Planted foot moves in -dir_sign at |vel_x| * dt in local space.
    # Left foot stays in [+0.06, +0.49] (or [-0.02..+0.41]); Right foot stays in [-0.49, -0.06].
    def _lat_foot(p_u: float, x_center: float, y_off: float) -> Tuple[Vector, float]:
        p = p_u % 1.0
        # Start of stance is ahead in dir_sign, end of stance is behind in -dir_sign
        x_start = x_center + dir_sign * (0.5 * travel)
        x_end = x_center - dir_sign * (0.5 * travel)
        if p < stance_frac:
            s = p / stance_frac
            x = _lerp(x_start, x_end, s)
            z = 0.090
            fp = 0.0
        else:
            s = (p - stance_frac) / (1.0 - stance_frac)
            x = _lerp(x_end, x_start, _smoothstep(s))
            z = 0.090 + 0.11 * math.sin(math.pi * s)
            fp = 0.08 * math.sin(math.pi * s)
        return Vector((x, y_off, z)), fp

    # Keep Left foot strictly on +X side (center +0.265 -> range [+0.05, +0.48])
    # and Right foot strictly on -X side (center -0.265 -> range [-0.48, -0.05])
    # with subtle front-back stagger (y = -0.03 vs +0.03) -> mathematically IMPOSSIBLE to collide!
    l_phase = step_u if dir_sign > 0.0 else (step_u + 0.5)
    r_phase = (step_u + 0.5) if dir_sign > 0.0 else step_u

    l_pos, l_fp = _lat_foot(l_phase, +0.265, -0.025)
    r_pos, r_fp = _lat_foot(r_phase, -0.265, +0.025)

    _solve_leg_ik(arm, "Left", l_pos, foot_pitch=l_fp, foot_yaw=0.10, knee_out_x=0.22)
    _solve_leg_ik(arm, "Right", r_pos, foot_pitch=r_fp, foot_yaw=-0.10, knee_out_x=0.22)

    _curl_fingers(arm, "Left", 0.65, 0.45)
    _curl_fingers(arm, "Right", 0.65, 0.45)


def _pose_turn_90(arm: bpy.types.Object, u: float, sign: float) -> None:
    """Turn_Left_90 (sign=+1) / Turn_Right_90 (sign=-1), 0.8s pivot step."""
    # Lead foot lifts on u in [0.10, 0.52], rotates and plants; trail foot follows on [0.48, 0.90]
    lead_u = _clamp((u - 0.08) / 0.44, 0.0, 1.0)
    trail_u = _clamp((u - 0.46) / 0.44, 0.0, 1.0)
    lead_lift = math.sin(math.pi * lead_u) if 0.0 < lead_u < 1.0 else 0.0
    trail_lift = math.sin(math.pi * trail_u) if 0.0 < trail_u < 1.0 else 0.0

    # Upper body anticipates the turn smoothly, then aligns
    anticipation = math.sin(math.pi * u)
    hip_drop = -0.035 - 0.025 * anticipation

    _set_loc(arm, "mixamorig:Hips", lx=0.025 * sign * (lead_lift - trail_lift), ly=hip_drop, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.04, ry=0.10 * sign * anticipation)
    _set_rot(arm, "mixamorig:Spine", rx=0.03, ry=0.14 * sign * anticipation)
    _set_rot(arm, "mixamorig:Spine1", rx=0.02, ry=0.12 * sign * anticipation)
    _set_rot(arm, "mixamorig:Spine2", rx=0.02, ry=0.10 * sign * anticipation)
    _set_rot(arm, "mixamorig:Neck", rx=-0.02, ry=0.12 * sign * anticipation)
    _set_rot(arm, "mixamorig:Head", rx=-0.02, ry=0.16 * sign * anticipation)

    # Balanced combat guard arms
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.03)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.10, rz=-0.22 - 0.10 * sign * anticipation)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.52)

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.03)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.10, rz=0.22 - 0.10 * sign * anticipation)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.52)

    _update_pose(arm)

    # Left turn (sign=+1): Left foot is lead, Right foot is trail.
    # Right turn (sign=-1): Right foot is lead, Left foot is trail.
    if sign > 0.0:
        l_pos = Vector((0.14 + 0.04 * lead_lift, -0.04 - 0.06 * lead_lift, 0.090 + 0.10 * lead_lift))
        r_pos = Vector((-0.14 - 0.03 * trail_lift, 0.04 + 0.05 * trail_lift, 0.090 + 0.09 * trail_lift))
        l_yaw = 0.25 * lead_lift
        r_yaw = -0.20 * trail_lift
    else:
        r_pos = Vector((-0.14 - 0.04 * lead_lift, -0.04 - 0.06 * lead_lift, 0.090 + 0.10 * lead_lift))
        l_pos = Vector((0.14 + 0.03 * trail_lift, 0.04 + 0.05 * trail_lift, 0.090 + 0.09 * trail_lift))
        r_yaw = -0.25 * lead_lift
        l_yaw = 0.20 * trail_lift

    _solve_leg_ik(arm, "Left", l_pos, foot_pitch=0.12 * (lead_lift if sign > 0 else trail_lift), foot_yaw=l_yaw)
    _solve_leg_ik(arm, "Right", r_pos, foot_pitch=0.12 * (trail_lift if sign > 0 else lead_lift), foot_yaw=r_yaw)

    _curl_fingers(arm, "Left", 0.45, 0.35)
    _curl_fingers(arm, "Right", 0.45, 0.35)


def _pose_jump_air(arm: bpy.types.Object, u: float) -> None:
    """Jump_Air (0.8s): takeoff crouch drive -> airborne knee tuck + arm balance -> descent leg prep."""
    if u < 0.18:
        # Takeoff crouch compression
        c = math.sin((u / 0.18) * math.pi)
        hip_y = -0.16 * c
        torso_lean = 0.18 * c
        l_ankle = Vector((0.13, -0.04, 0.090))
        r_ankle = Vector((-0.13, 0.02, 0.090))
        l_fp, r_fp = 0.0, 0.0
        arm_raise = -0.25 * c
    elif u < 0.72:
        # Airborne apex knee tuck
        a = (u - 0.18) / 0.54
        tuck = math.sin(math.pi * a)
        hip_y = 0.04 * tuck
        torso_lean = 0.12 * tuck
        l_ankle = Vector((0.14, -0.16 * tuck, 0.12 + 0.32 * tuck))
        r_ankle = Vector((-0.14, 0.14 * tuck, 0.12 + 0.26 * tuck))
        l_fp = -0.22 * tuck
        r_fp = -0.28 * tuck
        arm_raise = 0.65 * tuck
    else:
        # Descent leg extension prep for landing
        d = (u - 0.72) / 0.28
        s = _smoothstep(d)
        hip_y = _lerp(0.0, -0.05, s)
        torso_lean = _lerp(0.08, 0.12, s)
        l_ankle = Vector((0.13, _lerp(-0.04, -0.06, s), _lerp(0.14, 0.095, s)))
        r_ankle = Vector((-0.13, _lerp(0.04, 0.04, s), _lerp(0.14, 0.095, s)))
        l_fp = _lerp(-0.18, 0.10, s)
        r_fp = _lerp(-0.18, 0.08, s)
        arm_raise = _lerp(0.15, 0.05, s)

    _set_loc(arm, "mixamorig:Hips", lx=0.0, ly=hip_y, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=torso_lean)
    _set_rot(arm, "mixamorig:Spine", rx=torso_lean * 0.5)
    _set_rot(arm, "mixamorig:Spine1", rx=torso_lean * 0.4)
    _set_rot(arm, "mixamorig:Spine2", rx=torso_lean * 0.3)
    _set_rot(arm, "mixamorig:Neck", rx=-torso_lean * 0.5)
    _set_rot(arm, "mixamorig:Head", rx=-torso_lean * 0.4)

    # Arms swing up/out for airborne balance (clear of torso)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.10 * max(0.0, arm_raise))
    _set_rot(arm, "mixamorig:LeftArm", rx=-0.95 + 0.55 * arm_raise, rz=-0.22 - 0.25 * arm_raise)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.65 - 0.25 * max(0.0, arm_raise))

    _set_rot(arm, "mixamorig:RightShoulder", rx=0.10 * max(0.0, arm_raise))
    _set_rot(arm, "mixamorig:RightArm", rx=-0.95 + 0.55 * arm_raise, rz=0.22 + 0.25 * arm_raise)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.65 + 0.25 * max(0.0, arm_raise))

    _update_pose(arm)
    _solve_leg_ik(arm, "Left", l_ankle, foot_pitch=l_fp, knee_out_x=0.18)
    _solve_leg_ik(arm, "Right", r_ankle, foot_pitch=r_fp, knee_out_x=0.18)

    _curl_fingers(arm, "Left", 0.45, 0.35)
    _curl_fingers(arm, "Right", 0.45, 0.35)


def _pose_land_recover(arm: bpy.types.Object, u: float) -> None:
    """Land_Recover (0.6s): cushioned knee/hip impact compression -> smooth recovery to stance."""
    # Peak compression at u ~ 0.28, smooth recovery to 0 by u = 1.0
    if u < 0.28:
        comp = math.sin((u / 0.28) * (math.pi * 0.5))
    else:
        comp = math.cos(((u - 0.28) / 0.72) * (math.pi * 0.5)) ** 1.3

    hip_y = -0.025 - 0.22 * comp
    lean = 0.04 + 0.20 * comp

    _set_loc(arm, "mixamorig:Hips", lx=0.0, ly=hip_y, lz=-0.04 * comp)
    _set_rot(arm, "mixamorig:Hips", rx=lean * 0.6)
    _set_rot(arm, "mixamorig:Spine", rx=lean * 0.5)
    _set_rot(arm, "mixamorig:Spine1", rx=lean * 0.4)
    _set_rot(arm, "mixamorig:Spine2", rx=lean * 0.3)
    _set_rot(arm, "mixamorig:Neck", rx=-lean * 0.6)
    _set_rot(arm, "mixamorig:Head", rx=-lean * 0.5)

    # Arms counterbalance downward/outward on impact
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.04)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.05 + 0.25 * comp, rz=-0.18 - 0.22 * comp)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.42 - 0.35 * comp)

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.04)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.05 + 0.25 * comp, rz=0.18 + 0.22 * comp)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.42 + 0.35 * comp)

    _update_pose(arm)
    # Wide planted landing stance on exact z = 0.090
    _solve_leg_ik(arm, "Left", Vector((0.155, -0.04, 0.090)), foot_pitch=0.0, foot_yaw=0.10, knee_out_x=0.20)
    _solve_leg_ik(arm, "Right", Vector((-0.155, 0.03, 0.090)), foot_pitch=0.0, foot_yaw=-0.10, knee_out_x=0.20)

    _curl_fingers(arm, "Left", 0.45, 0.35)
    _curl_fingers(arm, "Right", 0.45, 0.35)


def _pose_rifle_aim_idle(arm: bpy.types.Object, u: float) -> None:
    """Rifle_Aim_Idle (1.333s loop): two-hand rifle aim stance, elbows naturally clear of ribcage."""
    t = 2.0 * math.pi * u
    breath = math.sin(t)
    micro = math.sin(t + 1.1)

    _set_loc(arm, "mixamorig:Hips", lx=0.005 * micro, ly=-0.055 + 0.004 * breath, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.06, ry=-0.24, rz=0.015)

    _set_rot(arm, "mixamorig:Spine", rx=0.05 - 0.010 * breath, ry=-0.06)
    _set_rot(arm, "mixamorig:Spine1", rx=0.04 - 0.014 * breath, ry=-0.05)
    _set_rot(arm, "mixamorig:Spine2", rx=0.03 - 0.016 * breath, ry=-0.04)
    # Head turns forward toward sights (+Y yaw compensates for torso turn)
    _set_rot(arm, "mixamorig:Neck", rx=-0.03 + 0.008 * breath, ry=0.18, rz=0.04)
    _set_rot(arm, "mixamorig:Head", rx=-0.04 + 0.008 * breath, ry=0.20, rz=0.05)

    _set_rot(arm, "mixamorig:RightShoulder", rx=0.06 + 0.01 * breath, rz=0.12)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.05 + 0.01 * breath, rz=-0.16)

    _update_pose(arm)

    # Planted staggered combat stance
    _solve_leg_ik(arm, "Left", Vector((0.155, -0.14, 0.090)), foot_pitch=0.0, foot_yaw=0.12, knee_out_x=0.18)
    _solve_leg_ik(arm, "Right", Vector((-0.165, 0.14, 0.090)), foot_pitch=0.0, foot_yaw=-0.22, knee_out_x=0.18)

    # Two-hand IK onto rifle pistol grip (Right) and handguard (Left),
    # with both elbow poles explicitly outward & downward so elbows never clip ribcage!
    r_grip = Vector((-0.145, -0.275, 1.325 + 0.005 * breath))
    l_guard = Vector((-0.055, -0.535, 1.345 + 0.005 * breath))

    _solve_arm_ik(
        arm, "Right",
        hand_target=r_grip,
        elbow_pole=Vector((-0.85, 0.25, -0.65)).normalized(),
        hand_rot=(0.08, 0.0, -0.12),
    )
    _solve_arm_ik(
        arm, "Left",
        hand_target=l_guard,
        elbow_pole=Vector((0.75, 0.20, -0.85)).normalized(),
        hand_rot=(-0.10, 0.0, 0.16),
    )

    _curl_fingers(arm, "Left", 0.90, 0.65)
    _curl_fingers(arm, "Right", 1.05, 0.78)


def _pose_hit_reaction(arm: bpy.types.Object, u: float) -> None:
    """Hit_Reaction (0.8s): sharp upper-chest impact stagger back + arm flinch + rear-foot brace + recovery."""
    if u <= 0.22:
        impact = math.sin((u / 0.22) * (math.pi * 0.5))
    else:
        decay = (u - 0.22) / 0.78
        impact = max(0.0, ((1.0 - decay) ** 2.0) * math.cos(decay * math.pi * 0.55))

    whip_u = _clamp(u - 0.05, 0.0, 1.0)
    if whip_u <= 0.24:
        whip = math.sin((whip_u / 0.24) * (math.pi * 0.5))
    else:
        d = (whip_u - 0.24) / 0.76
        whip = max(0.0, (1.0 - d) ** 2.0)

    # Hips knockback (+Y in Blender is backward -> negative local Z on Hips)
    _set_loc(arm, "mixamorig:Hips", lx=-0.03 * impact, ly=-0.065 * impact - 0.025, lz=-0.12 * impact)
    _set_rot(arm, "mixamorig:Hips", rx=-0.14 * impact, ry=-0.16 * impact, rz=0.05 * impact)

    # Upper chest snaps sharply backward
    _set_rot(arm, "mixamorig:Spine", rx=-0.22 * impact, ry=-0.10 * impact)
    _set_rot(arm, "mixamorig:Spine1", rx=-0.26 * impact, ry=-0.09 * impact)
    _set_rot(arm, "mixamorig:Spine2", rx=-0.28 * impact, ry=-0.08 * impact)
    _set_rot(arm, "mixamorig:Neck", rx=-0.22 * whip, ry=0.09 * whip)
    _set_rot(arm, "mixamorig:Head", rx=-0.30 * whip, ry=0.12 * whip)

    # Arms flinch outward/upward clear of torso, then settle back
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.12 * impact)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.08 + 0.62 * impact, rz=-0.22 + 0.36 * impact)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.45 - 0.35 * impact)

    _set_rot(arm, "mixamorig:RightShoulder", rx=0.12 * impact)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.08 + 0.54 * impact, rz=0.22 - 0.40 * impact)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.45 + 0.35 * impact)

    _update_pose(arm)

    # Left foot stays planted forward; right foot steps/braces backward (+Y) to catch stagger
    brace = math.sin(math.pi * _clamp(u / 0.65, 0.0, 1.0)) if u < 0.65 else 0.0
    _solve_leg_ik(arm, "Left", Vector((0.13, -0.05, 0.090)), foot_pitch=0.08 * impact, foot_yaw=0.06)
    _solve_leg_ik(
        arm, "Right",
        Vector((-0.145, 0.03 + 0.16 * impact, 0.090 + 0.04 * brace)),
        foot_pitch=-0.06 * impact,
        foot_yaw=-0.14 * impact,
    )

    curl = 0.45 - 0.25 * impact
    _curl_fingers(arm, "Left", curl, 0.25)
    _curl_fingers(arm, "Right", curl, 0.25)


# ---------------------------------------------------------------------------
# 6. Action Authoring & Evaluation (Exact Aether Y-up Export)
# ---------------------------------------------------------------------------


def _author_and_sample_action(
    scene: bpy.types.Scene,
    arm_obj: bpy.types.Object,
    action_name: str,
    num_frames: int,
    looping: bool,
    nominal_vel_local: List[float],
    nominal_yaw_rate: float,
    pose_fn: Callable[[bpy.types.Object, float], None],
) -> Tuple[bpy.types.Action, dict]:
    """Author a Blender 5.2 Action on frames 1..(num_frames+1) and sample exact Aether Y-up curves."""
    if arm_obj.animation_data is None:
        arm_obj.animation_data_create()

    for track in list(arm_obj.animation_data.nla_tracks):
        arm_obj.animation_data.nla_tracks.remove(track)

    action = bpy.data.actions.new(name=action_name)
    arm_obj.animation_data.action = action
    if hasattr(arm_obj.animation_data, "action_slot"):
        arm_obj.animation_data.action_slot = None

    scene.render.fps = FPS
    scene.frame_start = 1
    scene.frame_end = num_frames + 1

    bones = list(arm_obj.data.bones)
    bone_index = {b.name: i for i, b in enumerate(bones)}
    parent_indices = [bone_index[b.parent.name] if b.parent else None for b in bones]

    times: List[float] = []
    # per-joint samples
    all_trans: List[List[List[float]]] = [[] for _ in bones]
    all_rots: List[List[List[float]]] = [[] for _ in bones]
    prev_quats: List[Optional[Quaternion]] = [None for _ in bones]

    for f in range(1, num_frames + 2):
        scene.frame_set(f)
        u = (f - 1) / float(num_frames)
        if looping and f == num_frames + 1:
            u = 0.0  # exact wrap to frame 1

        _reset_pose(arm_obj)
        pose_fn(arm_obj, u)
        bpy.context.view_layer.update()

        # Keyframe every frame for exact IK fidelity (no Bezier overshoot)
        hips_pb = arm_obj.pose.bones["mixamorig:Hips"]
        hips_pb.keyframe_insert(data_path="location", frame=f)
        for pb in arm_obj.pose.bones:
            pb.keyframe_insert(data_path="rotation_euler", frame=f)

        # Sample exact evaluated world pose matrices -> Aether Y-up local TRS
        times.append(round((f - 1) / float(FPS), 6))
        w_a_list: List[Matrix] = []
        for i, b in enumerate(bones):
            w_b = arm_obj.pose.bones[b.name].matrix
            w_a = M_B2A @ w_b @ M_A2B
            w_a_list.append(w_a)

        for i, p_idx in enumerate(parent_indices):
            l_a = w_a_list[i] if p_idx is None else (w_a_list[p_idx].inverted() @ w_a_list[i])
            t, q, _ = l_a.decompose()
            q.normalize()
            if prev_quats[i] is not None and prev_quats[i].dot(q) < 0.0:
                q = -q
            prev_quats[i] = q.copy()

            all_trans[i].append([
                round(_finite(t.x), 6),
                round(_finite(t.y), 6),
                round(_finite(t.z), 6),
            ])
            # glam Quat order: [x, y, z, w]
            all_rots[i].append([
                round(_finite(q.x), 6),
                round(_finite(q.y), 6),
                round(_finite(q.z), 6),
                round(_finite(q.w), 6),
            ])

    scene.frame_set(1)

    # Keep joint_translations compact: always include root (0) + any joint whose translation varies
    rest_trans = []
    w_rest_a = [M_B2A @ b.matrix_local @ M_A2B for b in bones]
    for i, p_idx in enumerate(parent_indices):
        lr = w_rest_a[i] if p_idx is None else (w_rest_a[p_idx].inverted() @ w_rest_a[i])
        rt, _, _ = lr.decompose()
        rest_trans.append(rt)

    joint_translations = []
    for i in range(len(bones)):
        rt = rest_trans[i]
        varies = i == 0 or any(
            abs(v[0] - rt.x) > 1e-4 or abs(v[1] - rt.y) > 1e-4 or abs(v[2] - rt.z) > 1e-4
            for v in all_trans[i]
        )
        if varies:
            joint_translations.append([i, all_trans[i]])

    joint_rotations = [[i, all_rots[i]] for i in range(len(bones))]

    clip_dict = {
        "name": action_name,
        "duration": round(num_frames / float(FPS), 6),
        "fps": float(FPS),
        "looping": looping,
        "nominal_vel_local": [round(v, 6) for v in nominal_vel_local],
        "nominal_yaw_rate": round(nominal_yaw_rate, 6),
        "times": times,
        "joint_translations": joint_translations,
        "joint_rotations": joint_rotations,
    }
    return action, clip_dict


# ---------------------------------------------------------------------------
# 7. Export `synthetic_coliseum_rig.json`
# ---------------------------------------------------------------------------


def _mat4_to_cols_array_2d(m: Matrix) -> List[List[float]]:
    """Column-major 4x4 matching glam::Mat4::to_cols_array_2d()."""
    return [
        [round(_finite(m[r][c]), 6) for r in range(4)]
        for c in range(4)
    ]


def export_coliseum_rig_json(
    filepath: str,
    arm_obj: bpy.types.Object,
    mesh_obj: bpy.types.Object,
    clips: List[dict],
) -> int:
    bones = list(arm_obj.data.bones)
    bone_index = {b.name: i for i, b in enumerate(bones)}

    # 1. Skeleton in Aether Y-up
    w_rest_a = [M_B2A @ b.matrix_local @ M_A2B for b in bones]
    joints_json = []
    for i, b in enumerate(bones):
        p_idx = bone_index[b.parent.name] if b.parent else None
        l_rest = w_rest_a[i] if p_idx is None else (w_rest_a[p_idx].inverted() @ w_rest_a[i])
        t, q, s = l_rest.decompose()
        q.normalize()
        ibm = w_rest_a[i].inverted()
        joints_json.append({
            "name": b.name,
            "parent": p_idx,
            "rest_translation": [round(_finite(t.x), 6), round(_finite(t.y), 6), round(_finite(t.z), 6)],
            "rest_rotation": [round(_finite(q.x), 6), round(_finite(q.y), 6), round(_finite(q.z), 6), round(_finite(q.w), 6)],
            "rest_scale": [round(_finite(s.x), 6), round(_finite(s.y), 6), round(_finite(s.z), 6)],
            "inverse_bind_matrix": _mat4_to_cols_array_2d(ibm),
        })

    # 2. Rest-pose triangulated mesh + normalized weights (max 4 joints, sum = 1.0)
    mesh = mesh_obj.data
    mesh.calc_loop_triangles()
    uv_layer = mesh.uv_layers.active.data if mesh.uv_layers.active else None

    # Map vertex group index -> skeleton joint index
    vg_to_joint: Dict[int, int] = {}
    for vg in mesh_obj.vertex_groups:
        if vg.name in bone_index:
            vg_to_joint[vg.index] = bone_index[vg.name]

    positions: List[List[float]] = []
    normals: List[List[float]] = []
    uvs: List[List[float]] = []
    joints_arr: List[List[int]] = []
    weights_arr: List[List[float]] = []
    indices: List[int] = []

    vert_cache: Dict[Tuple[int, int, int, int, int, int], int] = {}

    def _vertex_skin(v: bpy.types.MeshVertex) -> Tuple[List[int], List[float]]:
        pairs: List[Tuple[int, float]] = []
        for g in v.groups:
            if g.group in vg_to_joint and g.weight > 1e-6 and math.isfinite(g.weight):
                pairs.append((vg_to_joint[g.group], float(g.weight)))
        pairs.sort(key=lambda x: x[1], reverse=True)
        pairs = pairs[:4]
        total = sum(w for _, w in pairs)
        if total <= 1e-6:
            return [0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]
        j = [0, 0, 0, 0]
        w = [0.0, 0.0, 0.0, 0.0]
        for k, (ji, wi) in enumerate(pairs):
            j[k] = ji
            w[k] = round(wi / total, 6)
        # Re-normalize after rounding so sum is exact 1.0
        s = sum(w)
        if s > 0.0:
            w[0] = round(w[0] + (1.0 - s), 6)
        return j, w

    for tri in mesh.loop_triangles:
        for li in tri.loops:
            loop = mesh.loops[li]
            vi = loop.vertex_index
            v = mesh.vertices[vi]
            co = v.co
            n = v.normal if tri.use_smooth else tri.normal
            uv = uv_layer[li].uv if uv_layer else Vector((0.0, 0.0))

            # Convert Blender (x, y, z) -> Aether (x, z, -y)
            px, py, pz = co.x, co.z, -co.y
            nv = Vector((n.x, n.z, -n.y))
            if nv.length < 1e-6:
                nv = Vector((0.0, 1.0, 0.0))
            else:
                nv.normalize()

            key = (
                vi,
                int(round(nv.x * 1000.0)),
                int(round(nv.y * 1000.0)),
                int(round(nv.z * 1000.0)),
                int(round(uv.x * 10000.0)),
                int(round(uv.y * 10000.0)),
            )
            out_idx = vert_cache.get(key)
            if out_idx is None:
                out_idx = len(positions)
                vert_cache[key] = out_idx
                positions.append([round(_finite(px), 6), round(_finite(py), 6), round(_finite(pz), 6)])
                normals.append([round(_finite(nv.x), 6), round(_finite(nv.y), 6), round(_finite(nv.z), 6)])
                uvs.append([round(_finite(uv.x), 6), round(_finite(uv.y), 6)])
                jv, wv = _vertex_skin(v)
                joints_arr.append(jv)
                weights_arr.append(wv)
            indices.append(out_idx)

    rig_data = {
        "name": "ColiseumHero",
        "skeleton": {"joints": joints_json},
        "mesh": {
            "positions": positions,
            "normals": normals,
            "uvs": uvs,
            "indices": indices,
            "joints": joints_arr,
            "weights": weights_arr,
        },
        "clips": clips,
    }

    with open(filepath, "w", encoding="utf-8") as fh:
        json.dump(rig_data, fh, separators=(",", ":"))

    return os.path.getsize(filepath)


# ---------------------------------------------------------------------------
# 8. Export `synthetic_coliseum_choreography.json` (480 frames = 16.0s @ 30 fps)
# ---------------------------------------------------------------------------


def export_coliseum_choreography_json(filepath: str) -> int:
    total_frames = 480
    dt = 1.0 / float(FPS)

    segments = [
        {"name": "Idle",        "clip": "Idle",           "start_frame": 0,   "end_frame": 54,  "transition_frame": 0},
        {"name": "Walk",        "clip": "Walk",           "start_frame": 54,  "end_frame": 114, "transition_frame": 54},
        {"name": "Run",         "clip": "Run",            "start_frame": 114, "end_frame": 174, "transition_frame": 114},
        {"name": "StrafeLeft",  "clip": "Strafe_Left",    "start_frame": 174, "end_frame": 204, "transition_frame": 174},
        {"name": "StrafeRight", "clip": "Strafe_Right",   "start_frame": 204, "end_frame": 234, "transition_frame": 204},
        {"name": "TurnLeft90",  "clip": "Turn_Left_90",   "start_frame": 234, "end_frame": 264, "transition_frame": 234},
        {"name": "TurnRight90", "clip": "Turn_Right_90",  "start_frame": 264, "end_frame": 294, "transition_frame": 264},
        {"name": "Jump",        "clip": "Jump_Air",       "start_frame": 294, "end_frame": 330, "transition_frame": 294},
        {"name": "Land",        "clip": "Land_Recover",   "start_frame": 330, "end_frame": 354, "transition_frame": 330},
        {"name": "AimOffset",   "clip": "Rifle_Aim_Idle", "start_frame": 354, "end_frame": 426, "transition_frame": 354},
        {"name": "HitReaction", "clip": "Hit_Reaction",   "start_frame": 426, "end_frame": 480, "transition_frame": 426},
    ]

    def _find_segment(f: int) -> dict:
        for seg in segments:
            if seg["start_frame"] <= f < seg["end_frame"]:
                return seg
        return segments[-1]

    pos = [0.0, 0.0, 0.0]
    yaw = 0.0
    cam_eye = [2.35, 1.35, 2.75]
    cam_target = [0.0, 0.98, 0.0]

    frames: List[dict] = []
    for f in range(total_frames):
        seg = _find_segment(f)
        sname = seg["name"]
        cname = seg["clip"]
        s0 = seg["start_frame"]
        s1 = seg["end_frame"]
        u = (f - s0) / float(max(1, s1 - s0 - 1))

        vel = [0.0, 0.0, 0.0]
        grounded = True
        aiming = False
        aim_yaw = 0.0
        aim_pitch = 0.0
        hit_trigger = (f == 428)

        if sname == "Idle":
            vel = [0.0, 0.0, 0.0]
            yaw = 0.0
        elif sname == "Walk":
            vel = [0.0, 0.0, 1.6]
            yaw = 0.0
        elif sname == "Run":
            vel = [0.0, 0.0, 4.8]
            yaw = 0.0
        elif sname == "StrafeLeft":
            vel = [-2.2, 0.0, 0.0]
            yaw = 0.0
        elif sname == "StrafeRight":
            vel = [2.2, 0.0, 0.0]
            yaw = 0.0
        elif sname == "TurnLeft90":
            vel = [0.0, 0.0, 0.0]
            yaw = (math.pi * 0.5) * _smoothstep(u)
        elif sname == "TurnRight90":
            vel = [0.0, 0.0, 0.0]
            yaw = (math.pi * 0.5) * (1.0 - _smoothstep(u))
        elif sname == "Jump":
            yaw = 0.0
            vel = [0.0, 0.0, 1.8]
            grounded = not (296 <= f <= 328)
            if not grounded:
                ju = (f - 296) / float(328 - 296)
                pos[1] = 4.0 * 0.85 * ju * (1.0 - ju)
                # Derivative of y wrt time: dy/dt = 4 * 0.85 * (1 - 2*ju) / (32 * dt)
                vel[1] = 4.0 * 0.85 * (1.0 - 2.0 * ju) / (32.0 * dt)
            else:
                pos[1] = 0.0
        elif sname == "Land":
            yaw = 0.0
            pos[1] = 0.0
            grounded = True
            vz = 1.8 * (1.0 - _smoothstep(u))
            vel = [0.0, 0.0, vz]
        elif sname == "AimOffset":
            yaw = 0.0
            pos[1] = 0.0
            aiming = True
            # Smooth sweep: yaw 0 -> -40 deg -> +40 deg -> 0; pitch 0 -> -22 deg -> +25 deg -> 0
            if u < 0.25:
                k = _smoothstep(u / 0.25)
                aim_yaw = math.radians(-40.0) * k
                aim_pitch = math.radians(-22.0) * k
            elif u < 0.75:
                k = _smoothstep((u - 0.25) / 0.50)
                aim_yaw = _lerp(math.radians(-40.0), math.radians(40.0), k)
                aim_pitch = _lerp(math.radians(-22.0), math.radians(25.0), k)
            else:
                k = _smoothstep((u - 0.75) / 0.25)
                aim_yaw = _lerp(math.radians(40.0), 0.0, k)
                aim_pitch = _lerp(math.radians(25.0), 0.0, k)
        elif sname == "HitReaction":
            yaw = 0.0
            pos[1] = 0.0
            vel = [0.0, 0.0, 0.0]

        # Advance horizontal position after frame 0
        if f > 0:
            pos[0] += vel[0] * dt
            pos[2] += vel[2] * dt

        # Smooth 3/4 side-front tracking camera framing boots + full upper body/rifle/visor
        desired_eye = [pos[0] + 2.35, pos[1] + 1.35, pos[2] + 2.75]
        desired_target = [pos[0], pos[1] + 0.98, pos[2]]
        if f == 0:
            cam_eye = desired_eye
            cam_target = desired_target
        else:
            cam_eye = _lerp_vec3(cam_eye, desired_eye, 0.18)
            cam_target = _lerp_vec3(cam_target, desired_target, 0.22)

        frames.append({
            "frame": f,
            "time_s": round(f * dt, 6),
            "segment": sname,
            "clip": cname,
            "pos": [round(pos[0], 6), round(pos[1], 6), round(pos[2], 6)],
            "yaw_rad": round(yaw, 6),
            "vel": [round(vel[0], 6), round(vel[1], 6), round(vel[2], 6)],
            "grounded": grounded,
            "aiming": aiming,
            "aim_yaw_rad": round(aim_yaw, 6),
            "aim_pitch_rad": round(aim_pitch, 6),
            "hit_trigger": hit_trigger,
            "camera_eye": [round(cam_eye[0], 6), round(cam_eye[1], 6), round(cam_eye[2], 6)],
            "camera_target": [round(cam_target[0], 6), round(cam_target[1], 6), round(cam_target[2], 6)],
            "fov_y_deg": 45.0,
        })

    assert len(frames) == total_frames
    choreo = {
        "fps": float(FPS),
        "total_frames": total_frames,
        "duration_s": round(total_frames / float(FPS), 6),
        "segments": segments,
        "frames": frames,
    }
    with open(filepath, "w", encoding="utf-8") as fh:
        json.dump(choreo, fh, separators=(",", ":"))
    return os.path.getsize(filepath)


# ---------------------------------------------------------------------------
# 9. FBX Export & Verification
# ---------------------------------------------------------------------------


def _export_fbx(
    filepath: str,
    objects_to_select: List[bpy.types.Object],
    active_obj: bpy.types.Object,
    bake_anim: bool = True,
) -> int:
    if bpy.context.active_object is not None and bpy.context.active_object.mode != "OBJECT":
        bpy.ops.object.mode_set(mode="OBJECT")

    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects_to_select:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = active_obj

    res = bpy.ops.export_scene.fbx(
        filepath=filepath,
        use_selection=True,
        global_scale=1.0,
        apply_unit_scale=True,
        add_leaf_bones=False,
        bake_anim=bake_anim,
        bake_anim_use_all_bones=bake_anim,
        bake_anim_use_nla_strips=False,
        bake_anim_use_all_actions=False,
        axis_forward="-Z",
        axis_up="Y",
    )
    if "FINISHED" not in res or not os.path.isfile(filepath):
        raise RuntimeError(f"FBX export failed for '{filepath}' (result={res})")

    size = os.path.getsize(filepath)
    if size == 0:
        raise RuntimeError(f"FBX export wrote 0 bytes for '{filepath}'")

    with open(filepath, "rb") as fh:
        header = fh.read(len(FBX_BINARY_MAGIC))
    if header != FBX_BINARY_MAGIC:
        raise RuntimeError(f"Exported file '{filepath}' is not a valid Kaydara FBX Binary")

    return size


def main() -> int:
    out_dir = DEFAULT_OUT_DIR
    os.makedirs(out_dir, exist_ok=True)

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps = FPS

    arm_obj, specs = create_mixamo_armature(scene)
    hero_mesh_obj = create_coliseum_hero_mesh(scene, arm_obj, specs)
    rifle_obj = create_coliseum_rifle_mesh(scene)

    # Export static rifle FBX
    rifle_path = os.path.join(out_dir, "Synthetic_Coliseum_Rifle.fbx")
    rifle_size = _export_fbx(rifle_path, [rifle_obj], rifle_obj, bake_anim=False)

    # All 11 synthetic animation clips
    clip_specs: List[Tuple[str, str, int, bool, List[float], float, Callable[[bpy.types.Object, float], None]]] = [
        ("Idle.fbx",           "Idle",           60, True,  [0.0, 0.0, 0.0],  0.0, _pose_idle),
        ("Walk.fbx",           "Walk",           30, True,  [0.0, 0.0, 1.6],  0.0, _pose_walk),
        ("Run.fbx",            "Run",            24, True,  [0.0, 0.0, 4.8],  0.0, _pose_run),
        ("Strafe_Left.fbx",    "Strafe_Left",    28, True,  [-2.2, 0.0, 0.0], 0.0, lambda a, u: _pose_strafe(a, u, -2.2)),
        ("Strafe_Right.fbx",   "Strafe_Right",   28, True,  [2.2, 0.0, 0.0],  0.0, lambda a, u: _pose_strafe(a, u, +2.2)),
        ("Turn_Left_90.fbx",   "Turn_Left_90",   24, False, [0.0, 0.0, 0.0],  +(math.pi * 0.5) / 0.8, lambda a, u: _pose_turn_90(a, u, +1.0)),
        ("Turn_Right_90.fbx",  "Turn_Right_90",  24, False, [0.0, 0.0, 0.0],  -(math.pi * 0.5) / 0.8, lambda a, u: _pose_turn_90(a, u, -1.0)),
        ("Jump_Air.fbx",       "Jump_Air",       24, False, [0.0, 0.0, 1.8],  0.0, _pose_jump_air),
        ("Land_Recover.fbx",   "Land_Recover",   18, False, [0.0, 0.0, 0.0],  0.0, _pose_land_recover),
        ("Rifle_Aim_Idle.fbx", "Rifle_Aim_Idle", 40, True,  [0.0, 0.0, 0.0],  0.0, _pose_rifle_aim_idle),
        ("Hit_Reaction.fbx",   "Hit_Reaction",   24, False, [0.0, 0.0, 0.0],  0.0, _pose_hit_reaction),
    ]

    exported_clips_json: List[dict] = []
    fbx_results: List[Tuple[str, str, int, int]] = [
        (rifle_path, "Static Mesh", 0, rifle_size),
    ]

    hero_path = os.path.join(out_dir, "Synthetic_Coliseum_Rig.fbx")
    for filename, action_name, num_frames, looping, nom_vel, nom_yaw, pose_fn in clip_specs:
        _, clip_dict = _author_and_sample_action(
            scene, arm_obj, action_name, num_frames, looping, nom_vel, nom_yaw, pose_fn
        )
        exported_clips_json.append(clip_dict)

        # Export Synthetic_Coliseum_Rig.fbx with Idle action embedded
        if action_name == "Idle":
            hero_size = _export_fbx(hero_path, [arm_obj, hero_mesh_obj], arm_obj, bake_anim=True)
            fbx_results.insert(0, (hero_path, "Idle + Synthetic Rig", num_frames, hero_size))

        clip_path = os.path.join(out_dir, filename)
        clip_size = _export_fbx(clip_path, [arm_obj], arm_obj, bake_anim=True)
        fbx_results.append((clip_path, action_name, num_frames, clip_size))

    # Export synthetic_coliseum_rig.json
    rig_json_path = os.path.join(out_dir, "synthetic_coliseum_rig.json")
    rig_json_size = export_coliseum_rig_json(rig_json_path, arm_obj, hero_mesh_obj, exported_clips_json)

    # Export synthetic_coliseum_choreography.json
    choreo_json_path = os.path.join(out_dir, "synthetic_coliseum_choreography.json")
    choreo_json_size = export_coliseum_choreography_json(choreo_json_path)

    print("=" * 78)
    print(f"Aether Synthetic Coliseum Test Rig Generated ({EXPECTED_BONE_COUNT} deform bones, {FPS} fps)")
    print(f"Output directory: {out_dir}")
    print("-" * 78)
    for filepath, label, nf, bsize in fbx_results:
        print(f"  {os.path.basename(filepath):<36} | {label:<20} | {nf:>2}f | {bsize:>10,} bytes")
    print(f"  {'synthetic_coliseum_rig.json':<36} | {'52j + 11 clips':<20} |    | {rig_json_size:>10,} bytes")
    print(f"  {'synthetic_coliseum_choreography.json':<36} | {'480 frames (16s)':<20} |    | {choreo_json_size:>10,} bytes")
    print("=" * 78)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
