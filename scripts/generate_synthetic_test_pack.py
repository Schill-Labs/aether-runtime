#!/usr/bin/env python3
"""Generate the Aether Engine Synthetic 52-Bone Test Rig Starter Pack using Blender 5.2.

Creates five synthetic binary FBX files under `assets/synthetic_starter_rig/`
(using the Mixamo 52-bone skeleton convention):
  1. synthetic_hero.fbx    - Synthetic skinned 52-bone mannequin + 60-frame Idle action
  2. Walking.fbx           - 52-bone armature + 30-frame synthetic Walking cycle
  3. Rifle Run.fbx         - 52-bone armature + 24-frame synthetic Rifle Run cycle
  4. Rifle Aiming Idle.fbx - 52-bone armature + 40-frame synthetic Rifle Aiming Idle action
  5. Hit Reaction.fbx      - 52-bone armature + 24-frame synthetic Hit Reaction stagger/recovery

Usage:
  blender -b --factory-startup -noaudio --python scripts/generate_synthetic_test_pack.py
"""
from __future__ import annotations

import math
import os
import sys
from typing import Callable, Dict, List, Optional, Tuple

import bmesh
import bpy
from mathutils import Matrix, Vector

FPS = 30
EXPECTED_BONE_COUNT = 52
FBX_BINARY_MAGIC = b"Kaydara FBX Binary  \x00"

# Default output directory: <engine>/assets/synthetic_starter_rig
SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
DEFAULT_OUT_DIR = os.path.normpath(
    os.path.join(SCRIPT_DIR, "..", "assets", "synthetic_starter_rig")
)


# ---------------------------------------------------------------------------
# 1. Exact 52-Bone Mixamo Skeleton Specification (Blender Z-up, meters)
#    Character faces -Y, Left is +X, Right is -X, Up is +Z.
# ---------------------------------------------------------------------------

# Tuple: (name, parent_name, head_xyz, tail_xyz, roll_align_xyz, use_connect)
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

    assert len(specs) == EXPECTED_BONE_COUNT, f"Expected {EXPECTED_BONE_COUNT} bones, got {len(specs)}"
    return specs


def create_mixamo_armature(scene: bpy.types.Scene) -> Tuple[bpy.types.Object, List[BoneSpec]]:
    specs = _build_bone_specs()
    arm_data = bpy.data.armatures.new("MixamoArmature")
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

    # Configure pose bones for predictable Euler XYZ animation authoring
    for pb in arm_obj.pose.bones:
        pb.rotation_mode = "XYZ"

    assert len(arm_data.bones) == EXPECTED_BONE_COUNT, (
        f"Armature bone count mismatch: {len(arm_data.bones)} != {EXPECTED_BONE_COUNT}"
    )
    assert all(b.use_deform for b in arm_data.bones), "All 52 bones must have use_deform=True"
    return arm_obj, specs


# ---------------------------------------------------------------------------
# 2. Stylized Athletic Tactical Humanoid Mesh (`MixamoHeroMesh`)
# ---------------------------------------------------------------------------


def _make_tactical_material() -> bpy.types.Material:
    mat = bpy.data.materials.new(name="TacticalArmorMat")
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if bsdf is None:
        bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
        out = next((n for n in nt.nodes if n.type == "OUTPUT_MATERIAL"), None)
        if out is None:
            out = nt.nodes.new("ShaderNodeOutputMaterial")
        nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Base Color"].default_value = (0.18, 0.24, 0.34, 1.0)
    bsdf.inputs["Metallic"].default_value = 0.2
    bsdf.inputs["Roughness"].default_value = 0.42
    return mat


def _add_lofted_capsule(
    bm: bmesh.types.BMesh,
    deform_layer: bmesh.types.BMLayerItem,
    vg_index: Dict[str, int],
    rings: List[Tuple[Vector, float, float, Dict[str, float]]],
    segments: int = 12,
    axis_u: Optional[Vector] = None,
    axis_v: Optional[Vector] = None,
    cap_start: bool = True,
    cap_end: bool = True,
) -> None:
    """Create a smooth closed lofted tube/capsule with per-ring bone weights."""
    assert len(rings) >= 2
    p_first = rings[0][0]
    p_last = rings[-1][0]
    tangent = (p_last - p_first)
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
        c0, _, _, w0 = rings[0]
        cap_v = bm.verts.new(c0 - tangent * (0.35 * min(rings[0][1], rings[0][2])))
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
        c1, _, _, w1 = rings[-1]
        cap_v = bm.verts.new(c1 + tangent * (0.35 * min(rings[-1][1], rings[-1][2])))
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
    deform_layer: bmesh.types.BMLayerItem,
    vg_index: Dict[str, int],
    center: Vector,
    size: Tuple[float, float, float],
    weights: Dict[str, float],
    bevel_width: float = 0.0,
) -> None:
    """Create an axis-aligned beveled box weighted to the given bone(s)."""
    mat = Matrix.Translation(center) @ Matrix.Diagonal((size[0], size[1], size[2], 1.0))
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

    for v in all_verts:
        if not v.is_valid:
            continue
        for bname, w in weights.items():
            if w > 1e-5:
                v[deform_layer][vg_index[bname]] = w
        for f in v.link_faces:
            f.smooth = True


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
    segments: int = 10,
) -> None:
    """Create a smooth tapered limb segment with joint blend weights at ends."""
    rings: List[Tuple[Vector, float, float, Dict[str, float]]] = []
    fractions = [0.0, 0.18, 0.5, 0.82, 1.0]
    for t in fractions:
        pos = p0.lerp(p1, t)
        rx = r0[0] * (1.0 - t) + r1[0] * t
        ry = r0[1] * (1.0 - t) + r1[1] * t
        # Slight athletic muscle bulge at mid-segment
        bulge = 1.0 + 0.08 * math.sin(math.pi * t)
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


def create_synthetic_hero_mesh(
    scene: bpy.types.Scene,
    arm_obj: bpy.types.Object,
    specs: List[BoneSpec],
) -> bpy.types.Object:
    mesh_data = bpy.data.meshes.new("MixamoHeroMeshData")
    mesh_obj = bpy.data.objects.new("MixamoHeroMesh", mesh_data)
    scene.collection.objects.link(mesh_obj)

    # Create all 52 vertex groups matching the exact Mixamo bone names
    vg_index: Dict[str, int] = {}
    bone_map: Dict[str, Tuple[Vector, Vector]] = {}
    for idx, (bname, _, head, tail, _, _) in enumerate(specs):
        mesh_obj.vertex_groups.new(name=bname)
        vg_index[bname] = idx
        bone_map[bname] = (Vector(head), Vector(tail))

    bm = bmesh.new()
    deform_layer = bm.verts.layers.deform.verify()

    # 1. Athletic Torso (Pelvis -> Waist -> Chest -> Shoulders)
    torso_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, 0.0, 0.88)), 0.145, 0.105, {"mixamorig:Hips": 1.0}),
        (Vector((0.0, 0.0, 0.96)), 0.155, 0.112, {"mixamorig:Hips": 0.9, "mixamorig:Spine": 0.1}),
        (Vector((0.0, 0.0, 1.05)), 0.138, 0.100, {"mixamorig:Hips": 0.35, "mixamorig:Spine": 0.65}),
        (Vector((0.0, 0.0, 1.15)), 0.142, 0.105, {"mixamorig:Spine": 0.75, "mixamorig:Spine1": 0.25}),
        (Vector((0.0, -0.006, 1.26)), 0.172, 0.122, {"mixamorig:Spine1": 0.75, "mixamorig:Spine2": 0.25}),
        (Vector((0.0, -0.010, 1.37)), 0.192, 0.128, {"mixamorig:Spine2": 0.9, "mixamorig:Spine1": 0.1}),
        (Vector((0.0, 0.0, 1.45)), 0.145, 0.102, {"mixamorig:Spine2": 0.85, "mixamorig:Neck": 0.15}),
    ]
    _add_lofted_capsule(
        bm,
        deform_layer,
        vg_index,
        torso_rings,
        segments=16,
        axis_u=Vector((1.0, 0.0, 0.0)),
        axis_v=Vector((0.0, 1.0, 0.0)),
    )

    # Chest armor plate accent (subtle tactical silhouette)
    _add_weighted_box(
        bm,
        deform_layer,
        vg_index,
        center=Vector((0.0, -0.105, 1.33)),
        size=(0.24, 0.045, 0.18),
        weights={"mixamorig:Spine2": 0.8, "mixamorig:Spine1": 0.2},
        bevel_width=0.012,
    )

    # 2. Neck
    neck_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, 0.0, 1.45)), 0.062, 0.062, {"mixamorig:Spine2": 0.4, "mixamorig:Neck": 0.6}),
        (Vector((0.0, 0.0, 1.51)), 0.056, 0.056, {"mixamorig:Neck": 0.9, "mixamorig:Head": 0.1}),
        (Vector((0.0, 0.0, 1.57)), 0.058, 0.058, {"mixamorig:Neck": 0.35, "mixamorig:Head": 0.65}),
    ]
    _add_lofted_capsule(
        bm,
        deform_layer,
        vg_index,
        neck_rings,
        segments=12,
        axis_u=Vector((1.0, 0.0, 0.0)),
        axis_v=Vector((0.0, 1.0, 0.0)),
    )

    # 3. Sculpted Tactical Helmet / Head + Visor
    head_rings: List[Tuple[Vector, float, float, Dict[str, float]]] = [
        (Vector((0.0, -0.005, 1.56)), 0.070, 0.082, {"mixamorig:Head": 0.9, "mixamorig:Neck": 0.1}),
        (Vector((0.0, -0.008, 1.62)), 0.088, 0.104, {"mixamorig:Head": 1.0}),
        (Vector((0.0, -0.006, 1.69)), 0.092, 0.108, {"mixamorig:Head": 1.0}),
        (Vector((0.0, 0.002, 1.75)), 0.072, 0.086, {"mixamorig:Head": 1.0}),
        (Vector((0.0, 0.006, 1.78)), 0.038, 0.046, {"mixamorig:Head": 1.0}),
    ]
    _add_lofted_capsule(
        bm,
        deform_layer,
        vg_index,
        head_rings,
        segments=14,
        axis_u=Vector((1.0, 0.0, 0.0)),
        axis_v=Vector((0.0, 1.0, 0.0)),
    )
    # Sculpted tactical visor ridge on front (-Y) of helmet
    _add_weighted_box(
        bm,
        deform_layer,
        vg_index,
        center=Vector((0.0, -0.095, 1.675)),
        size=(0.145, 0.042, 0.052),
        weights={"mixamorig:Head": 1.0},
        bevel_width=0.010,
    )

    # 4. Left & Right Deltoids, Arms, Forearms, Palms, and 30 Articulated Fingers
    for side, sign in (("Left", 1.0), ("Right", -1.0)):
        sh_name = f"mixamorig:{side}Shoulder"
        arm_name = f"mixamorig:{side}Arm"
        fa_name = f"mixamorig:{side}ForeArm"
        hand_name = f"mixamorig:{side}Hand"

        sh_h, sh_t = bone_map[sh_name]
        arm_h, arm_t = bone_map[arm_name]
        fa_h, fa_t = bone_map[fa_name]
        hand_h, hand_t = bone_map[hand_name]

        # Deltoid / Shoulder pauldron
        _add_limb_segment(
            bm, deform_layer, vg_index,
            sh_h + Vector((sign * 0.05, 0.0, 0.0)),
            sh_t + Vector((sign * 0.04, 0.0, 0.0)),
            (0.068, 0.064), (0.064, 0.060),
            sh_name, "mixamorig:Spine2", arm_name, segments=12,
        )
        # Upper Arm
        _add_limb_segment(
            bm, deform_layer, vg_index,
            arm_h, arm_t,
            (0.056, 0.054), (0.046, 0.045),
            arm_name, sh_name, fa_name, segments=12,
        )
        # Forearm
        _add_limb_segment(
            bm, deform_layer, vg_index,
            fa_h, fa_t,
            (0.046, 0.044), (0.034, 0.032),
            fa_name, arm_name, hand_name, segments=12,
        )
        # Palm
        palm_center = hand_h.lerp(hand_t, 0.5)
        _add_weighted_box(
            bm,
            deform_layer,
            vg_index,
            center=palm_center,
            size=(0.088, 0.078, 0.026),
            weights={hand_name: 0.9, fa_name: 0.1},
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
                    bname, p_bone, c_bone, segments=6,
                )

    # 5. Left & Right Thighs, Shins, and Tactical Boots
    for side in ("Left", "Right"):
        ul_name = f"mixamorig:{side}UpLeg"
        lg_name = f"mixamorig:{side}Leg"
        ft_name = f"mixamorig:{side}Foot"
        tb_name = f"mixamorig:{side}ToeBase"

        ul_h, ul_t = bone_map[ul_name]
        lg_h, lg_t = bone_map[lg_name]
        ft_h, ft_t = bone_map[ft_name]
        tb_h, tb_t = bone_map[tb_name]

        # Thigh
        _add_limb_segment(
            bm, deform_layer, vg_index,
            ul_h, ul_t,
            (0.086, 0.084), (0.062, 0.062),
            ul_name, "mixamorig:Hips", lg_name, segments=12,
        )
        # Shin / Calf
        _add_limb_segment(
            bm, deform_layer, vg_index,
            lg_h, lg_t,
            (0.060, 0.060), (0.044, 0.046),
            lg_name, ul_name, ft_name, segments=12,
        )
        # Tactical Boot (heel + instep)
        boot_center = Vector((ft_h.x, -0.045, 0.046))
        _add_weighted_box(
            bm,
            deform_layer,
            vg_index,
            center=boot_center,
            size=(0.096, 0.145, 0.088),
            weights={ft_name: 0.85, lg_name: 0.15},
            bevel_width=0.014,
        )
        # Boot Toe Cap
        toe_center = Vector((tb_h.x, -0.148, 0.030))
        _add_weighted_box(
            bm,
            deform_layer,
            vg_index,
            center=toe_center,
            size=(0.092, 0.090, 0.056),
            weights={tb_name: 0.85, ft_name: 0.15},
            bevel_width=0.012,
        )

    # Recalculate normals & assign clean box-projected UVs
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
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

    bm.to_mesh(mesh_data)
    bm.free()
    mesh_data.update()

    # Assign sleek dark tactical PBR material
    mat = _make_tactical_material()
    mesh_data.materials.append(mat)

    # Bind to Armature with ARMATURE modifier
    mesh_obj.parent = arm_obj
    mod = mesh_obj.modifiers.new(name="Armature", type="ARMATURE")
    mod.object = arm_obj
    mod.use_vertex_groups = True

    # Enforce <= 4 bone influences per vertex and normalize all weights
    bpy.ops.object.select_all(action="DESELECT")
    mesh_obj.select_set(True)
    bpy.context.view_layer.objects.active = mesh_obj
    bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
    bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)

    return mesh_obj


# ---------------------------------------------------------------------------
# 3. Procedural Keyframed Action Authoring (Blender 5.2 Compatible)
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


def _curl_fingers(
    arm_obj: bpy.types.Object,
    side: str,
    curl_amount: float,
    thumb_curl: float = 0.35,
) -> None:
    """Curl all 15 finger bones on the given hand naturally."""
    # Local +Z is world +Z (dorsal/back of hand). Curling palm-ward is -X rotation on fingers
    # for Left (+X) and +X? Wait: for both Left and Right hands, local +X points forward (-Y) on Left
    # and backward (+Y) on Right, while local +Z is up (+Z). To curl downward toward -Z (palm):
    # rotating local +Y toward local -Z is NEGATIVE rot_x on BOTH Left and Right!
    for fname in ("Index", "Middle", "Ring", "Pinky"):
        for seg, mult in ((1, 0.8), (2, 1.0), (3, 0.7)):
            bname = f"mixamorig:{side}Hand{fname}{seg}"
            _set_rot(arm_obj, bname, rx=-curl_amount * mult)
    # Thumb curls inward & slightly down
    sign = 1.0 if side == "Left" else -1.0
    for seg, mult in ((1, 0.6), (2, 0.8), (3, 0.6)):
        bname = f"mixamorig:{side}HandThumb{seg}"
        _set_rot(arm_obj, bname, rx=-thumb_curl * mult * 0.5, rz=-sign * thumb_curl * mult * 0.5)


def _author_action(
    scene: bpy.types.Scene,
    arm_obj: bpy.types.Object,
    action_name: str,
    num_frames: int,
    pose_fn: Callable[[bpy.types.Object, int, int], None],
    key_step: int = 2,
) -> bpy.types.Action:
    """Create a fresh Blender 5.2 Action and keyframe all 52 bones smoothly."""
    if arm_obj.animation_data is None:
        arm_obj.animation_data_create()

    # Clear existing NLA strips so export_scene.fbx bakes only this action
    for track in list(arm_obj.animation_data.nla_tracks):
        arm_obj.animation_data.nla_tracks.remove(track)

    action = bpy.data.actions.new(name=action_name)
    arm_obj.animation_data.action = action
    if hasattr(arm_obj.animation_data, "action_slot"):
        arm_obj.animation_data.action_slot = None

    scene.render.fps = FPS
    scene.frame_start = 1
    scene.frame_end = num_frames

    # Build frame sample list always including frame 1 and num_frames
    frames = list(range(1, num_frames + 1, key_step))
    if frames[-1] != num_frames:
        frames.append(num_frames)

    for f in frames:
        scene.frame_set(f)
        _reset_pose(arm_obj)
        pose_fn(arm_obj, f, num_frames)

        # Insert location on Hips and rotation_euler on all 52 bones
        hips_pb = arm_obj.pose.bones["mixamorig:Hips"]
        hips_pb.keyframe_insert(data_path="location", frame=f)
        for pb in arm_obj.pose.bones:
            pb.keyframe_insert(data_path="rotation_euler", frame=f)

    scene.frame_set(1)
    return action


# --- Action 1: Idle (60 frames, breathing & subtle weight shift) ---
def _pose_idle(arm: bpy.types.Object, frame: int, total: int) -> None:
    t = 2.0 * math.pi * (frame - 1) / (total - 1)
    breath = math.sin(t)
    sway = math.sin(t + 0.6)

    # Subtle hip weight shift (local Hips: +X=left, +Y=up, +Z=forward)
    _set_loc(arm, "mixamorig:Hips", lx=0.014 * sway, ly=-0.005 * (1.0 - math.cos(2.0 * t)), lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.02, ry=0.025 * sway, rz=-0.02 * sway)

    # Breathing in spine/chest
    _set_rot(arm, "mixamorig:Spine", rx=0.02 - 0.015 * breath, rz=0.015 * sway)
    _set_rot(arm, "mixamorig:Spine1", rx=-0.025 * breath)
    _set_rot(arm, "mixamorig:Spine2", rx=-0.03 * breath, ry=-0.02 * sway)
    _set_rot(arm, "mixamorig:Neck", rx=0.02 + 0.015 * breath)
    _set_rot(arm, "mixamorig:Head", rx=0.02 * breath, ry=0.045 * math.sin(t - 0.4))

    # Relaxed arms lowered from T-pose
    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.06 + 0.02 * breath)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.26 + 0.03 * breath, rz=-0.10)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.26 - 0.02 * breath)
    _set_rot(arm, "mixamorig:LeftHand", rx=-0.05)

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.06 + 0.02 * breath)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.26 + 0.03 * breath, rz=0.10)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.26 + 0.02 * breath)
    _set_rot(arm, "mixamorig:RightHand", rx=-0.05)

    # Relaxed standing legs with slight athletic knee softness
    _set_rot(arm, "mixamorig:LeftUpLeg", rx=0.04, rz=-0.03)
    _set_rot(arm, "mixamorig:LeftLeg", rx=-0.08)
    _set_rot(arm, "mixamorig:LeftFoot", rx=0.04)

    _set_rot(arm, "mixamorig:RightUpLeg", rx=0.04, rz=0.03)
    _set_rot(arm, "mixamorig:RightLeg", rx=-0.08)
    _set_rot(arm, "mixamorig:RightFoot", rx=0.04)

    _curl_fingers(arm, "Left", 0.30, 0.25)
    _curl_fingers(arm, "Right", 0.30, 0.25)


# --- Action 2: Walking (30 frames, two-peak knee bend, ankle roll, hip sway, opposite arm swing) ---
def _pose_walking(arm: bpy.types.Object, frame: int, total: int) -> None:
    phase = 2.0 * math.pi * (frame - 1) / (total - 1)

    # Hip vertical double-frequency bob & lateral weight shift
    hip_bob = -0.028 * math.cos(2.0 * phase)
    hip_sway = 0.028 * math.sin(phase)
    pelvis_yaw = 0.09 * math.sin(phase)
    pelvis_roll = -0.045 * math.sin(phase)

    _set_loc(arm, "mixamorig:Hips", lx=hip_sway, ly=hip_bob, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.05, ry=pelvis_yaw, rz=pelvis_roll)

    # Spine counter-rotation and subtle forward lean
    _set_rot(arm, "mixamorig:Spine", rx=0.04, ry=-0.05 * math.sin(phase), rz=0.025 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine1", rx=0.03, ry=-0.05 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine2", rx=0.02, ry=-0.04 * math.sin(phase))
    _set_rot(arm, "mixamorig:Neck", rx=-0.03, ry=0.03 * math.sin(phase))
    _set_rot(arm, "mixamorig:Head", rx=-0.03, ry=0.03 * math.sin(phase))

    # Realistic two-peak gait curve per leg (left = phase, right = phase + pi)
    for side, p in (("Left", phase), ("Right", phase + math.pi)):
        # Thigh swing: forward (+) at heel strike / swing, backward (-) at push-off
        thigh_pitch = 0.44 * math.sin(p) + 0.05
        # Two-peak knee flexion (always <= 0):
        # Peak 1 (stance shock absorption ~0.18 rad) + Peak 2 (swing clearance ~0.88 rad)
        swing_flex = max(0.0, -math.cos(p - 0.35))
        stance_flex = max(0.0, math.sin(p + 0.6)) * 0.22
        knee_pitch = -(0.06 + 0.84 * (swing_flex ** 1.2) + stance_flex)
        # Ankle roll: dorsiflex on heel-strike/swing, plantarflex on push-off
        ankle_pitch = -0.22 * math.sin(p - 0.55) + 0.06
        toe_pitch = max(0.0, -math.sin(p + 0.2)) * 0.38

        _set_rot(arm, f"mixamorig:{side}UpLeg", rx=thigh_pitch)
        _set_rot(arm, f"mixamorig:{side}Leg", rx=knee_pitch)
        _set_rot(arm, f"mixamorig:{side}Foot", rx=ankle_pitch)
        _set_rot(arm, f"mixamorig:{side}ToeBase", rx=toe_pitch)

    # Opposite arm swing (Left arm forward when Right leg is forward)
    l_swing = -math.sin(phase)
    r_swing = math.sin(phase)

    _set_rot(arm, "mixamorig:LeftShoulder", rx=-0.04, rz=-0.04 * l_swing)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.24, rz=-(0.40 * l_swing + 0.06))
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-(0.32 + 0.26 * max(0.0, l_swing)))

    _set_rot(arm, "mixamorig:RightShoulder", rx=-0.04, rz=0.04 * r_swing)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.24, rz=(0.40 * r_swing + 0.06))
    _set_rot(arm, "mixamorig:RightForeArm", rz=(0.32 + 0.26 * max(0.0, r_swing)))

    _curl_fingers(arm, "Left", 0.35, 0.30)
    _curl_fingers(arm, "Right", 0.35, 0.30)


# --- Action 3: Rifle Run (24 frames, energetic sprint legs + raised rifle-ready arms + forward lean) ---
def _pose_rifle_run(arm: bpy.types.Object, frame: int, total: int) -> None:
    phase = 2.0 * math.pi * (frame - 1) / (total - 1)

    # Energetic sprint bounce & forward lean
    hip_bob = -0.055 * math.cos(2.0 * phase) - 0.04
    hip_sway = 0.025 * math.sin(phase)

    _set_loc(arm, "mixamorig:Hips", lx=hip_sway, ly=hip_bob, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.14, ry=0.12 * math.sin(phase), rz=-0.05 * math.sin(phase))

    # Forward athletic torso lean + slight rifle-ready twist
    _set_rot(arm, "mixamorig:Spine", rx=0.12, ry=-0.12 - 0.05 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine1", rx=0.10, ry=-0.10 - 0.04 * math.sin(phase))
    _set_rot(arm, "mixamorig:Spine2", rx=0.06, ry=-0.08)
    _set_rot(arm, "mixamorig:Neck", rx=-0.14, ry=0.14)
    _set_rot(arm, "mixamorig:Head", rx=-0.12, ry=0.14)

    # High-energy sprint legs
    for side, p in (("Left", phase), ("Right", phase + math.pi)):
        thigh_pitch = 0.82 * math.sin(p) + 0.14
        swing_tuck = max(0.0, -math.cos(p - 0.25))
        knee_pitch = -(0.14 + 1.32 * (swing_tuck ** 1.1) + 0.22 * max(0.0, math.sin(p + 0.5)))
        ankle_pitch = -0.32 * math.sin(p - 0.45) + 0.05
        toe_pitch = max(0.0, -math.sin(p + 0.15)) * 0.48

        _set_rot(arm, f"mixamorig:{side}UpLeg", rx=thigh_pitch)
        _set_rot(arm, f"mixamorig:{side}Leg", rx=knee_pitch)
        _set_rot(arm, f"mixamorig:{side}Foot", rx=ankle_pitch)
        _set_rot(arm, f"mixamorig:{side}ToeBase", rx=toe_pitch)

    # Raised rifle-ready arms held across chest with run bob
    arm_bob = 0.045 * math.sin(2.0 * phase)
    # Right arm (trigger hand tucked near right ribs/chest)
    _set_rot(arm, "mixamorig:RightShoulder", rx=0.06, rz=0.14)
    _set_rot(arm, "mixamorig:RightArm", rx=-0.82 + arm_bob, ry=-0.25, rz=0.58)
    _set_rot(arm, "mixamorig:RightForeArm", rx=-0.12, rz=1.35)
    _set_rot(arm, "mixamorig:RightHand", rx=0.10, rz=-0.15)

    # Left arm (support hand extended across to hold rifle forend)
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.08, rz=-0.18)
    _set_rot(arm, "mixamorig:LeftArm", rx=-0.72 + arm_bob, ry=0.20, rz=-0.92)
    _set_rot(arm, "mixamorig:LeftForeArm", rx=0.18, rz=-1.05)
    _set_rot(arm, "mixamorig:LeftHand", rx=-0.15, rz=0.20)

    _curl_fingers(arm, "Left", 0.95, 0.70)
    _curl_fingers(arm, "Right", 1.05, 0.75)


# --- Action 4: Rifle Aiming Idle (40 frames, shouldered aim stance + subtle breathing) ---
def _pose_rifle_aiming_idle(arm: bpy.types.Object, frame: int, total: int) -> None:
    t = 2.0 * math.pi * (frame - 1) / (total - 1)
    breath = math.sin(t)
    micro = math.sin(t + 1.1)

    # Low athletic combat stance
    _set_loc(arm, "mixamorig:Hips", lx=0.006 * micro, ly=-0.055 + 0.004 * breath, lz=0.0)
    _set_rot(arm, "mixamorig:Hips", rx=0.08, ry=-0.32, rz=0.02)

    # Upper body angled into shouldered rifle sights
    _set_rot(arm, "mixamorig:Spine", rx=0.07 - 0.012 * breath, ry=-0.08)
    _set_rot(arm, "mixamorig:Spine1", rx=0.05 - 0.018 * breath, ry=-0.06)
    _set_rot(arm, "mixamorig:Spine2", rx=0.04 - 0.022 * breath, ry=-0.04)
    # Head turned toward target (+Y yaw compensates for torso turn) and tucked slightly to cheek weld
    _set_rot(arm, "mixamorig:Neck", rx=-0.04 + 0.01 * breath, ry=0.22, rz=0.06)
    _set_rot(arm, "mixamorig:Head", rx=-0.05 + 0.01 * breath, ry=0.26, rz=0.08)

    # Staggered planted combat stance legs
    _set_rot(arm, "mixamorig:LeftUpLeg", rx=0.32, ry=0.14, rz=-0.08)
    _set_rot(arm, "mixamorig:LeftLeg", rx=-0.38)
    _set_rot(arm, "mixamorig:LeftFoot", rx=0.08)

    _set_rot(arm, "mixamorig:RightUpLeg", rx=-0.16, ry=-0.18, rz=0.10)
    _set_rot(arm, "mixamorig:RightLeg", rx=-0.26)
    _set_rot(arm, "mixamorig:RightFoot", rx=0.34)
    _set_rot(arm, "mixamorig:RightToeBase", rx=0.12)

    # Right arm: stock welded into right shoulder, elbow tucked
    _set_rot(arm, "mixamorig:RightShoulder", rx=0.12 + 0.015 * breath, rz=0.22)
    _set_rot(arm, "mixamorig:RightArm", rx=-0.42 + 0.015 * breath, ry=-0.35, rz=0.88)
    _set_rot(arm, "mixamorig:RightForeArm", rx=-0.15, rz=1.68)
    _set_rot(arm, "mixamorig:RightHand", rx=0.12, rz=-0.22)

    # Left arm: raised forward supporting rifle handguard
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.10 + 0.015 * breath, rz=-0.28)
    _set_rot(arm, "mixamorig:LeftArm", rx=-0.24 + 0.018 * breath, ry=0.24, rz=-1.18)
    _set_rot(arm, "mixamorig:LeftForeArm", rx=0.32, rz=-0.88)
    _set_rot(arm, "mixamorig:LeftHand", rx=-0.18, rz=0.25)

    _curl_fingers(arm, "Left", 0.90, 0.65)
    _curl_fingers(arm, "Right", 1.05, 0.80)


# --- Action 5: Hit Reaction (24 frames, chest snap-back stagger + recovery) ---
def _pose_hit_reaction(arm: bpy.types.Object, frame: int, total: int) -> None:
    # Normalized time u in [0, 1]
    u = (frame - 1) / (total - 1)

    # Fast impact rise peaking at u ~ 0.22, followed by damped recovery to 0
    if u <= 0.22:
        impact = math.sin((u / 0.22) * (math.pi * 0.5))
    else:
        decay = (u - 0.22) / 0.78
        impact = ((1.0 - decay) ** 2.1) * math.cos(decay * math.pi * 0.65)
        impact = max(0.0, impact)

    # Secondary delayed head whip peaking slightly after torso snap
    whip_u = max(0.0, min(1.0, u - 0.05))
    if whip_u <= 0.24:
        whip = math.sin((whip_u / 0.24) * (math.pi * 0.5))
    else:
        d = (whip_u - 0.24) / 0.76
        whip = max(0.0, ((1.0 - d) ** 2.0))

    # Hips knockback (local +Z is forward -Y, so negative lz shifts hips BACKWARD +Y)
    _set_loc(arm, "mixamorig:Hips", lx=-0.03 * impact, ly=-0.065 * impact, lz=-0.13 * impact)
    _set_rot(arm, "mixamorig:Hips", rx=-0.16 * impact, ry=-0.18 * impact, rz=0.06 * impact)

    # Chest snaps sharply backward (-X pitch on spine bones)
    _set_rot(arm, "mixamorig:Spine", rx=-0.22 * impact, ry=-0.12 * impact)
    _set_rot(arm, "mixamorig:Spine1", rx=-0.28 * impact, ry=-0.10 * impact)
    _set_rot(arm, "mixamorig:Spine2", rx=-0.30 * impact, ry=-0.08 * impact)
    _set_rot(arm, "mixamorig:Neck", rx=-0.24 * whip, ry=0.10 * whip)
    _set_rot(arm, "mixamorig:Head", rx=-0.34 * whip, ry=0.14 * whip)

    # Arms flail outward/upward on impact, then settle back to guard
    _set_rot(arm, "mixamorig:LeftShoulder", rx=0.12 * impact)
    _set_rot(arm, "mixamorig:LeftArm", rx=-1.12 + 0.68 * impact, rz=-0.18 + 0.42 * impact)
    _set_rot(arm, "mixamorig:LeftForeArm", rz=-0.45 - 0.35 * impact)

    _set_rot(arm, "mixamorig:RightShoulder", rx=0.12 * impact)
    _set_rot(arm, "mixamorig:RightArm", rx=-1.12 + 0.58 * impact, rz=0.18 - 0.48 * impact)
    _set_rot(arm, "mixamorig:RightForeArm", rz=0.45 + 0.35 * impact)

    # Legs brace and stagger slightly
    _set_rot(arm, "mixamorig:LeftUpLeg", rx=0.10 + 0.32 * impact, rz=-0.04)
    _set_rot(arm, "mixamorig:LeftLeg", rx=-0.16 - 0.38 * impact)
    _set_rot(arm, "mixamorig:LeftFoot", rx=0.08 + 0.22 * impact)

    _set_rot(arm, "mixamorig:RightUpLeg", rx=0.06 - 0.14 * impact, rz=0.04)
    _set_rot(arm, "mixamorig:RightLeg", rx=-0.16 - 0.22 * impact)
    _set_rot(arm, "mixamorig:RightFoot", rx=0.10 + 0.20 * impact)

    # Hands open slightly on shock then close
    curl = 0.45 - 0.25 * impact
    _curl_fingers(arm, "Left", curl, 0.25)
    _curl_fingers(arm, "Right", curl, 0.25)


# ---------------------------------------------------------------------------
# 4. FBX Export & Verification
# ---------------------------------------------------------------------------


def _export_fbx(
    filepath: str,
    objects_to_select: List[bpy.types.Object],
    active_obj: bpy.types.Object,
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
        add_leaf_bones=False,
        bake_anim=True,
        bake_anim_use_all_bones=True,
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

    # Start from a completely clean factory scene
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps = FPS

    arm_obj, specs = create_mixamo_armature(scene)
    mesh_obj = create_synthetic_hero_mesh(scene, arm_obj, specs)

    exports: List[Tuple[str, str, int, Callable[[bpy.types.Object, int, int], None], bool]] = [
        ("synthetic_hero.fbx", "Idle", 60, _pose_idle, True),
        ("Walking.fbx", "Walking", 30, _pose_walking, False),
        ("Rifle Run.fbx", "Rifle Run", 24, _pose_rifle_run, False),
        ("Rifle Aiming Idle.fbx", "Rifle Aiming Idle", 40, _pose_rifle_aiming_idle, False),
        ("Hit Reaction.fbx", "Hit Reaction", 24, _pose_hit_reaction, False),
    ]

    results: List[Tuple[str, str, int, int]] = []
    for filename, action_name, num_frames, pose_fn, include_mesh in exports:
        _author_action(scene, arm_obj, action_name, num_frames, pose_fn, key_step=2)
        filepath = os.path.join(out_dir, filename)
        sel = [arm_obj, mesh_obj] if include_mesh else [arm_obj]
        byte_size = _export_fbx(filepath, sel, arm_obj)
        results.append((filepath, action_name, num_frames, byte_size))

    print("=" * 72)
    print(f"Aether Synthetic 52-Bone Test Rig Pack Generated ({EXPECTED_BONE_COUNT} deform bones, {FPS} fps)")
    print(f"Output directory: {out_dir}")
    print("-" * 72)
    for filepath, action_name, num_frames, byte_size in results:
        print(f"  {os.path.basename(filepath):<24} | {action_name:<18} | {num_frames:>2}f | {byte_size:>10,} bytes")
        print(f"    -> {filepath}")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
