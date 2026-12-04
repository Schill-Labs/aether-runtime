"""Deterministic fixture generators in temp directories + read-only repo fixture helpers."""

from __future__ import annotations

import hashlib
import json
import math
import shutil
import struct
import uuid
import zipfile
import zlib
from pathlib import Path
from typing import Any, Sequence


def existing_public_paths(engine_root: Path) -> dict[str, Any]:
    """Return verified read-only paths under ``engine/public/``."""
    pub = Path(engine_root) / "public"
    return {
        "public_dir": pub,
        "scenes_index": pub / "scenes" / "index.json",
        "scenes": {
            name: pub / "scenes" / f"{name}.json"
            for name in ("agent_demo", "arena", "vault", "photoreal_studio")
        },
        "lantern_glb": pub / "scenes" / "photoreal-studio" / "Lantern.glb",
        "studio_hdr": pub / "scenes" / "photoreal-studio" / "studio_small_08_2k.hdr",
        "ground_r8": pub / "scenes" / "photoreal-studio" / "ground-visibility.r8",
        "agent_manifest": pub / "agent" / "manifest.json",
        "agent_tools": pub / "agent" / "tools.json",
    }


def existing_eval_paths(engine_root: Path) -> dict[str, Path]:
    """Return verified read-only fixture paths under ``engine/evals/fixtures/``."""
    fixtures_dir = Path(engine_root) / "evals" / "fixtures"
    out: dict[str, Path] = {}
    if fixtures_dir.is_dir():
        for item in sorted(fixtures_dir.glob("*.json")):
            out[item.stem] = item
    return out


def build_minimal_glb_bytes() -> bytes:
    """Build a minimal valid glTF 2.0 binary (``.glb``) triangle with ``POSITION`` min/max."""
    positions = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
    normals = struct.pack("<9f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    uvs = struct.pack("<6f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    indices = struct.pack("<3H", 0, 1, 2) + b"\x00\x00"  # 6 bytes + 2B pad -> 104B total

    bin_chunk = positions + normals + uvs + indices
    assert len(bin_chunk) == 104

    gltf_json = {
        "asset": {"version": "2.0", "generator": "aether-e2e-fixture"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "TriangleNode", "mesh": 0}],
        "meshes": [
            {
                "name": "TriangleMesh",
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                        "indices": 3,
                        "material": 0,
                        "mode": 4,
                    }
                ],
            }
        ],
        "materials": [
            {
                "name": "TestMat",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.8, 0.45, 0.25, 1.0],
                    "metallicFactor": 0.25,
                    "roughnessFactor": 0.55,
                },
            }
        ],
        "buffers": [{"byteLength": len(bin_chunk)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 72, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0.0, 0.0, 0.0],
                "max": [1.0, 1.0, 0.0],
            },
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"},
        ],
    }

    json_bytes = json.dumps(gltf_json, separators=(",", ":")).encode("utf-8")
    pad_len = (4 - (len(json_bytes) % 4)) % 4
    json_padded = json_bytes + (b" " * pad_len)

    total_len = 12 + 8 + len(json_padded) + 8 + len(bin_chunk)
    header = struct.pack("<4sII", b"glTF", 2, total_len)
    chunk0_hdr = struct.pack("<I4s", len(json_padded), b"JSON")
    chunk1_hdr = struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
    return header + chunk0_hdr + json_padded + chunk1_hdr + bin_chunk


def build_minimal_hdr_bytes() -> bytes:
    """Build a minimal valid Radiance RGBE (``.hdr``) 2x2 image."""
    header = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n"
    # Width < 8 uses raw uncompressed 4-byte RGBE pixels per Radiance RGBE spec
    pixels = bytes([128, 128, 128, 128]) * 4
    return header + pixels


def write_minimal_glb(path: Path) -> Path:
    """Write a minimal valid glTF 2.0 binary (``.glb``) triangle with ``POSITION`` min/max."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_glb_bytes())
    return p


def write_minimal_hdr(path: Path) -> Path:
    """Write a minimal valid Radiance RGBE (``.hdr``) file."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_hdr_bytes())
    return p


def write_minimal_obj(path: Path, *, with_mtl: bool = True) -> Path:
    """Write a minimal valid Wavefront ``.obj`` (and optional ``.mtl``)."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    lines = ["# AetherEngine E2E minimal OBJ"]
    if with_mtl:
        mtl_name = f"{p.stem}.mtl"
        mtl_path = p.with_suffix(".mtl")
        mtl_path.write_text(
            "newmtl TestMat\n"
            "Kd 0.8 0.5 0.2\n"
            "Pr 0.4\n"
            "Pm 0.1\n",
            encoding="utf-8",
        )
        lines.append(f"mtllib {mtl_name}")
        lines.append("usemtl TestMat")
    lines.extend(
        [
            "v 0.0 0.0 0.0",
            "v 1.0 0.0 0.0",
            "v 0.0 1.0 0.0",
            "vt 0.0 0.0",
            "vt 1.0 0.0",
            "vt 0.0 1.0",
            "vn 0.0 0.0 1.0",
            "f 1/1/1 2/2/1 3/3/1",
        ]
    )
    p.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return p


def build_minimal_wav_bytes(
    sample_rate: int = 44100,
    channels: int = 2,
    frames: int = 256,
) -> bytes:
    """Build a valid 44-byte-header PCM16 RIFF/WAVE payload compatible with ``aether_core::decode_wav``."""
    bits = 16
    block_align = channels * (bits // 8)
    byte_rate = sample_rate * block_align
    data_len = frames * block_align
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF",
        36 + data_len,
        b"WAVE",
        b"fmt ",
        16,
        1,
        channels,
        sample_rate,
        byte_rate,
        block_align,
        bits,
        b"data",
        data_len,
    )
    samples = bytearray()
    for i in range(frames):
        val = int(10000 * math.sin(2.0 * math.pi * 440.0 * i / sample_rate))
        for _ in range(channels):
            samples.extend(struct.pack("<h", val))
    return header + bytes(samples)


def write_minimal_wav(
    path: Path,
    *,
    sample_rate: int = 44100,
    channels: int = 2,
    frames: int = 256,
) -> Path:
    """Write a valid 44-byte-header PCM16 RIFF/WAVE file compatible with ``aether_core::decode_wav``."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_wav_bytes(sample_rate=sample_rate, channels=channels, frames=frames))
    return p


def write_aether_project_json(path: Path, *, name: str = "E2ETestProject") -> Path:
    """Write an ``aether.project.v1`` JSON scene accepted by ``native_load_project``."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "version": "aether.project.v1",
        "name": name,
        "entities": [
            {
                "kind": "monolith",
                "x": 0.0,
                "y": 0.5,
                "z": 0.0,
                "yaw": 0.0,
                "scale": 1.0,
                "tag": "e2e_crate",
                "tags": ["e2e_crate", "prop"],
                "material": "brushed_metal",
            },
            {
                "kind": "orb",
                "x": 2.5,
                "y": 0.5,
                "z": -1.5,
                "yaw": 0.3,
                "scale": 0.8,
                "tag": "e2e_orb",
                "tags": ["e2e_orb", "pickup"],
                "material": "gold",
            },
        ],
        "camera": {
            "eye": [0.0, 2.2, 6.0],
            "target": [0.0, 0.6, 0.0],
            "fovy_deg": 60.0,
        },
        "light": {
            "direction": [-0.4, -0.8, -0.4],
            "color": [1.0, 0.96, 0.9],
            "intensity": 2.8,
        },
        "point_lights": [
            {
                "position": [1.0, 2.5, 1.0],
                "color": [0.4, 0.75, 1.0],
                "intensity": 4.0,
                "radius": 8.0,
                "cast_shadows": False,
            }
        ],
        "render_config": {"taa": True, "ray_shadows": False},
    }
    p.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    return p


def write_aether_scene_text(path: Path, *, scene_name: str = "E2EDeterministicScene") -> Path:
    """Write a deterministic diffable text-native ``.aether`` scene file."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    content = (
        "# AetherEngine Text Scene v1\n"
        f'scene "{scene_name}" {{\n'
        '  entity "Floor" {\n'
        '    kind = "plane"\n'
        "    transform = [0.0, 0.0, 0.0] rot [0.0, 0.0, 0.0] scale [12.0, 1.0, 12.0]\n"
        '    material = "concrete"\n'
        "  }\n"
        '  entity "HeroCrate" {\n'
        '    kind = "cube"\n'
        "    transform = [0.0, 0.5, -2.0] rot [0.0, 0.0, 0.0] scale [1.0, 1.0, 1.0]\n"
        '    material = "brushed_metal"\n'
        '    tags = ["prop", "cover"]\n'
        "  }\n"
        '  light "Sun" {\n'
        '    type = "directional"\n'
        "    direction = [-0.4, -0.85, -0.35]\n"
        "    color = [1.0, 0.95, 0.88]\n"
        "    intensity = 3.0\n"
        "  }\n"
        "}\n"
    )
    p.write_text(content, encoding="utf-8")
    return p


def create_unity_project_fixture(root: Path) -> Path:
    """Create a deterministic Unity project directory matching ``project_porter.rs`` schemas."""
    proj = Path(root)
    (proj / "ProjectSettings").mkdir(parents=True, exist_ok=True)
    (proj / "ProjectSettings" / "ProjectVersion.txt").write_text(
        "m_EditorVersion: 2022.3.20f1\n",
        encoding="utf-8",
    )

    assets = proj / "Assets"
    meshes = assets / "Meshes"
    mats = assets / "Materials"
    anims = assets / "Animations"
    scripts = assets / "Scripts"
    scenes = assets / "Scenes"
    for d in (meshes, mats, anims, scripts, scenes):
        d.mkdir(parents=True, exist_ok=True)

    mesh_guid = "11111111222233334444555566667777"
    mat_guid = "aaaa1111bbbb2222cccc3333dddd4444"
    script_guid = "99998888777766665555444433332222"
    anim_guid = "abcdef0123456789abcdef0123456789"
    tex_guid = "00112233445566778899aabbccddeeff"

    def write_meta(asset_path: Path, guid: str) -> None:
        Path(f"{asset_path}.meta").write_text(f"fileFormatVersion: 2\nguid: {guid}\n", encoding="utf-8")

    obj_path = write_minimal_obj(meshes / "HeroProp.obj", with_mtl=False)
    write_meta(obj_path, mesh_guid)

    mat_path = mats / "HeroMat.mat"
    mat_path.write_text(
        "%YAML 1.1\n"
        "%TAG !u! tag:unity3d.com,2011:\n"
        "--- !u!21 &2100000\n"
        "Material:\n"
        "  m_Name: HeroMat\n"
        "  m_SavedProperties:\n"
        "    m_TexEnvs:\n"
        "    - _BaseMap:\n"
        f"        m_Texture: {{fileID: 2800000, guid: {tex_guid}, type: 3}}\n"
        "    m_Floats:\n"
        "    - _Metallic: 0.8\n"
        "    - _Smoothness: 0.72\n"
        "    - _Cutoff: 0.5\n"
        "    - _Cull: 2\n"
        "    m_Colors:\n"
        "    - _BaseColor: {r: 0.75, g: 0.35, b: 0.2, a: 1}\n"
        "    - _EmissionColor: {r: 0.0, g: 0.0, b: 0.0, a: 1}\n",
        encoding="utf-8",
    )
    write_meta(mat_path, mat_guid)

    anim_path = anims / "HeroIdle.anim"
    anim_path.write_text(
        "%YAML 1.1\n"
        "%TAG !u! tag:unity3d.com,2011:\n"
        "--- !u!74 &7400000\n"
        "AnimationClip:\n"
        "  m_Name: HeroIdle\n"
        "  m_SampleRate: 60\n",
        encoding="utf-8",
    )
    write_meta(anim_path, anim_guid)

    cs_path = scripts / "HeroController.cs"
    cs_path.write_text(
        "using UnityEngine;\n\n"
        "public class HeroController : MonoBehaviour\n"
        "{\n"
        "    public float health = 100.0f;\n"
        "    private CharacterController controller;\n"
        "    private AudioSource audioSource;\n\n"
        "    void Start()\n"
        "    {\n"
        "        controller = GetComponent<CharacterController>();\n"
        "        audioSource = GetComponent<AudioSource>();\n"
        "    }\n\n"
        "    void Update()\n"
        "    {\n"
        '        float move = Input.GetAxis("Vertical");\n'
        "        if (Input.GetButtonDown(\"Jump\") && Physics.Raycast(transform.position, Vector3.down, 1.5f))\n"
        "        {\n"
        "            audioSource.Play();\n"
        "        }\n"
        "    }\n"
        "}\n",
        encoding="utf-8",
    )
    write_meta(cs_path, script_guid)

    scene_path = scenes / "Main.unity"
    scene_path.write_text(
        "%YAML 1.1\n"
        "%TAG !u! tag:unity3d.com,2011:\n"
        "--- !u!1 &100\n"
        "GameObject:\n"
        "  m_Name: HeroCrate\n"
        "--- !u!4 &101\n"
        "Transform:\n"
        "  m_GameObject: {fileID: 100}\n"
        "  m_LocalPosition: {x: 1.5, y: 0.5, z: -2.0}\n"
        "  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n"
        "  m_LocalScale: {x: 1, y: 1, z: 1}\n"
        "  m_Father: {fileID: 0}\n"
        "--- !u!33 &102\n"
        "MeshFilter:\n"
        "  m_GameObject: {fileID: 100}\n"
        f"  m_Mesh: {{fileID: 4300000, guid: {mesh_guid}, type: 3}}\n"
        "--- !u!114 &103\n"
        "MonoBehaviour:\n"
        "  m_GameObject: {fileID: 100}\n"
        f"  m_Script: {{fileID: 11500000, guid: {script_guid}, type: 3}}\n"
        "--- !u!1 &200\n"
        "GameObject:\n"
        "  m_Name: KeyLight\n"
        "--- !u!4 &201\n"
        "Transform:\n"
        "  m_GameObject: {fileID: 200}\n"
        "  m_LocalPosition: {x: 0, y: 4, z: 0}\n"
        "  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n"
        "  m_LocalScale: {x: 1, y: 1, z: 1}\n"
        "  m_Father: {fileID: 0}\n"
        "--- !u!108 &202\n"
        "Light:\n"
        "  m_GameObject: {fileID: 200}\n"
        "  m_Type: 2\n"
        "  m_Color: {r: 1, g: 0.9, b: 0.8, a: 1}\n"
        "  m_Intensity: 2.5\n"
        "  m_Range: 12\n"
        "--- !u!1 &300\n"
        "GameObject:\n"
        "  m_Name: Main Camera\n"
        "--- !u!4 &301\n"
        "Transform:\n"
        "  m_GameObject: {fileID: 300}\n"
        "  m_LocalPosition: {x: 0, y: 2, z: -6}\n"
        "  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n"
        "  m_LocalScale: {x: 1, y: 1, z: 1}\n"
        "  m_Father: {fileID: 0}\n"
        "--- !u!20 &302\n"
        "Camera:\n"
        "  m_GameObject: {fileID: 300}\n",
        encoding="utf-8",
    )
    return proj


def create_unreal_project_fixture(
    root: Path,
    *,
    project_name: str = "AetherSampleUnreal",
) -> Path:
    """Create a deterministic Unreal Engine project directory matching ``project_porter.rs``."""
    proj = Path(root)
    (proj / "Config").mkdir(parents=True, exist_ok=True)
    (proj / "Levels").mkdir(parents=True, exist_ok=True)
    (proj / "Source" / project_name).mkdir(parents=True, exist_ok=True)

    uproject = {
        "FileVersion": 3,
        "EngineAssociation": "5.4",
        "Modules": [{"Name": project_name, "Type": "Runtime", "LoadingPhase": "Default"}],
        "Plugins": [
            {"Name": "Niagara", "Enabled": True},
            {"Name": "EnhancedInput", "Enabled": True},
            {"Name": "Chaos", "Enabled": True},
        ],
    }
    (proj / f"{project_name}.uproject").write_text(json.dumps(uproject, indent=2), encoding="utf-8")

    (proj / "Config" / "DefaultEngine.ini").write_text(
        "[/Script/Engine.RendererSettings]\n"
        "r.RayTracing=True\n"
        "r.DynamicGlobalIlluminationMethod=1\n"
        "r.DefaultFeature.AutoExposure=True\n",
        encoding="utf-8",
    )

    (proj / "Levels" / "Main.t3d").write_text(
        "Begin Map\n"
        "  Begin Level\n"
        "    Begin Actor Class=/Script/Engine.StaticMeshActor Name=HeroPillar_0\n"
        '      ActorLabel="HeroPillar"\n'
        "      StaticMesh=/Game/Meshes/SM_Pillar.SM_Pillar\n"
        "      RelativeLocation=(X=200.0,Y=0.0,Z=100.0)\n"
        "      RelativeRotation=(Pitch=0.0,Yaw=45.0,Roll=0.0)\n"
        "      RelativeScale3D=(X=1.0,Y=1.0,Z=2.0)\n"
        "    End Actor\n"
        "    Begin Actor Class=/Script/Engine.PointLight Name=KeyPointLight_0\n"
        '      ActorLabel="KeyPointLight"\n'
        "      RelativeLocation=(X=0.0,Y=150.0,Z=300.0)\n"
        "      Intensity=3200.0\n"
        "      AttenuationRadius=900.0\n"
        "      LightColor=(B=200,G=230,R=255,A=255)\n"
        "    End Actor\n"
        "  End Level\n"
        "End Map\n",
        encoding="utf-8",
    )

    (proj / "Source" / project_name / "HeroCharacter.cpp").write_text(
        '#include "HeroCharacter.h"\n\n'
        "void AHeroCharacter::BeginPlay() { Super::BeginPlay(); }\n"
        "void AHeroCharacter::Tick(float DeltaTime)\n"
        "{\n"
        "    Super::Tick(DeltaTime);\n"
        "    FHitResult Hit;\n"
        "    GetWorld()->LineTraceSingleByChannel(Hit, GetActorLocation(), GetActorLocation() + FVector(0, 0, -150), ECC_Visibility);\n"
        "    ApplyDamage(this, 10.0f, nullptr, this, nullptr);\n"
        "    PlaySound(nullptr);\n"
        "}\n",
        encoding="utf-8",
    )
    return proj


def create_aetherport_bundle(
    dest: Path,
    *,
    engine: str = "unity",
    as_zip: bool = False,
) -> Path:
    """Create a deterministic ``.aetherport`` bundle (dir or zip) compatible with both current and M5 schemas."""
    eng = engine.lower()
    coord_space = "unreal_cm" if eng == "unreal" else "unity_lh"

    target = Path(dest)
    bundle_dir = target.with_suffix("") if as_zip else target
    if bundle_dir.exists():
        shutil.rmtree(bundle_dir)
    (bundle_dir / "assets").mkdir(parents=True, exist_ok=True)
    (bundle_dir / "scripts").mkdir(parents=True, exist_ok=True)
    (bundle_dir / "parity").mkdir(parents=True, exist_ok=True)

    write_minimal_glb(bundle_dir / "assets" / "hero_prop.glb")
    write_aether_scene_text(bundle_dir / "scene.aether", scene_name=f"Ported_{eng}")

    companion_export = {
        "project_name": f"Ported_{eng}_Project",
        "engine": eng,
        "coordinate_space": coord_space,
        "actors": [
            {
                "name": "PortedCrate",
                "source_type": "StaticMeshActor" if eng == "unreal" else "GameObject",
                "position": [100.0, 0.0, 50.0] if eng == "unreal" else [1.0, 0.5, 2.0],
                "rotation_deg": {"yaw": 30.0},
                "scale": 1.0,
                "kind": "cube",
                "material": "brushed_metal",
                "mesh_hint": "assets/hero_prop.glb",
                "scripts": ["HeroLogic"],
            }
        ],
        "lights": [
            {
                "name": "PortedKeyLight",
                "type": "point",
                "position": [0.0, 300.0, 200.0] if eng == "unreal" else [0.0, 3.0, 2.0],
                "color": [1.0, 0.92, 0.85],
                "intensity": 3.0,
                "range": 10.0,
            }
        ],
        "materials": [
            {
                "name": "PortedMetal",
                "albedo": [0.75, 0.78, 0.82],
                "metallic": 0.85,
                "roughness": 0.3,
            }
        ],
        "blueprints": [
            {
                "name": "HeroLogic",
                "trigger": "on_start",
                "actions": ["log_ready"],
            }
        ],
    }

    manifest = {
        "format": "aetherport.v1",
        "source_engine": eng,
        "coordinate_space": coord_space,
        "scale_to_meters": 0.01 if eng == "unreal" else 1.0,
        "scene": "scene.aether",
        "assets": ["assets/hero_prop.glb"],
        "scripts": ["scripts/hero_logic.json"],
        "parity_report": "parity/parity_report.json",
    }

    (bundle_dir / f"aether_{eng}_export.json").write_text(
        json.dumps(companion_export, indent=2), encoding="utf-8"
    )
    (bundle_dir / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    (bundle_dir / "scripts" / "hero_logic.json").write_text(
        json.dumps({"name": "HeroLogic", "source_lang": "cpp" if eng == "unreal" else "csharp", "nodes": []}, indent=2),
        encoding="utf-8",
    )
    (bundle_dir / "parity" / "parity_report.json").write_text(
        json.dumps({"ssim": 0.99, "psnr_db": 42.0, "status": "baseline"}, indent=2),
        encoding="utf-8",
    )

    if as_zip:
        target.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(target, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for item in sorted(bundle_dir.rglob("*")):
                if item.is_file():
                    zf.write(item, arcname=item.relative_to(bundle_dir).as_posix())
        shutil.rmtree(bundle_dir)
        return target
    return bundle_dir


def create_mock_forge3d_dir(base_dir: Path) -> Path:
    """Create a deterministic ``FORGE3D_HOME`` mock directory with ``generate.py``."""
    forge_dir = Path(base_dir)
    if forge_dir.name.lower() != "forge3d":
        forge_dir = forge_dir / "forge3d"
    forge_dir.mkdir(parents=True, exist_ok=True)
    glb_literal = repr(build_minimal_glb_bytes())
    (forge_dir / "generate.py").write_text(
        '"""Deterministic mock Forge3D generator for AetherEngine E2E tests."""\n'
        "import argparse\n"
        "import json\n"
        "from pathlib import Path\n\n"
        "def main() -> None:\n"
        "    p = argparse.ArgumentParser()\n"
        "    p.add_argument('--prompt', default='mock')\n"
        "    p.add_argument('--output', default='mock_out.glb')\n"
        "    args, _ = p.parse_known_args()\n"
        "    out = Path(args.output)\n"
        "    out.parent.mkdir(parents=True, exist_ok=True)\n"
        f"    out.write_bytes({glb_literal})\n"
        "    print(json.dumps({'ok': True, 'prompt': args.prompt, 'output': str(out)}))\n\n"
        "if __name__ == '__main__':\n"
        "    main()\n",
        encoding="utf-8",
    )
    (forge_dir / "README.md").write_text("# Mock Forge3D Home\n", encoding="utf-8")
    return forge_dir


# ---------------------------------------------------------------------------
# Phase 0-3 (P01..P17) deterministic fixture generators
# ---------------------------------------------------------------------------


def build_invalid_gltf_json() -> str:
    """Build a JSON-valid but structurally invalid glTF 2.0 document for validator/gate negative tests."""
    invalid_doc = {
        "asset": {"version": "2.0", "generator": "aether-e2e-invalid-fixture"},
        "scene": 99,
        "scenes": [{"nodes": [42]}],
        "nodes": [{"name": "BrokenNode", "mesh": 77}],
        "meshes": [
            {
                "name": "BrokenMesh",
                "primitives": [
                    {
                        "attributes": {"POSITION": 0},
                        "indices": 1,
                        "material": 12,
                    }
                ],
            }
        ],
        "buffers": [{"uri": "data:application/octet-stream;base64,AAAA", "byteLength": 4096}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 128}],
        "accessors": [
            {
                "bufferView": 9,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                # Missing required POSITION min/max bounds and invalid bufferView index 9
            },
            {
                "bufferView": 0,
                "componentType": 5123,
                "count": 3,
                "type": "SCALAR",
            },
        ],
    }
    return json.dumps(invalid_doc, indent=2)


def write_invalid_gltf(path: Path) -> Path:
    """Write a structurally invalid glTF 2.0 JSON file (``.gltf``)."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(build_invalid_gltf_json(), encoding="utf-8")
    return p


def _crc8_flac(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            if crc & 0x80:
                crc = ((crc << 1) ^ 0x07) & 0xFF
            else:
                crc = (crc << 1) & 0xFF
    return crc


def _crc16_flac(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            if crc & 0x8000:
                crc = ((crc << 1) ^ 0x8005) & 0xFFFF
            else:
                crc = (crc << 1) & 0xFFFF
    return crc


def build_minimal_flac_bytes(sample_rate: int = 44100, channels: int = 1) -> bytes:
    """Build a minimal spec-compliant 16-bit mono/stereo FLAC stream with a CONSTANT silent frame (192 samples)."""
    if channels != 1:
        channels = 1  # Keep single-channel CONSTANT frame encoding deterministic and minimal
    block_size = 192
    bits_per_sample = 16
    streaminfo_pack = (
        (sample_rate << 44)
        | ((channels - 1) << 41)
        | ((bits_per_sample - 1) << 36)
        | (block_size & 0xFFFFFFFFF)
    )
    streaminfo = struct.pack(">HH", block_size, block_size) + b"\x00\x00\x00" + b"\x00\x00\x00" + struct.pack(">Q", streaminfo_pack) + (b"\x00" * 16)
    assert len(streaminfo) == 34
    meta_hdr = struct.pack(">I", 0x80000000 | len(streaminfo))

    # Frame header: sync=0xFFF8, blocksize=192 (0x1) & sample_rate=44.1kHz (0x9) -> 0x19,
    # ch=1 (0x0) & bps=16 (0x4 << 1 = 0x08), frame_num=0 (0x00)
    sr_code = 0x9 if sample_rate == 44100 else (0xA if sample_rate == 48000 else 0x0)
    if sr_code == 0x0:
        raise ValueError("build_minimal_flac_bytes supports 44100 or 48000 Hz")
    frame_hdr_body = bytes([0xFF, 0xF8, (0x1 << 4) | sr_code, 0x08, 0x00])
    frame_hdr = frame_hdr_body + bytes([_crc8_flac(frame_hdr_body)])
    # CONSTANT subframe (type=0, wasted_bits=0 -> 0x00) + 16-bit sample 0x0000
    subframe = b"\x00\x00\x00"
    frame_no_crc = frame_hdr + subframe
    frame = frame_no_crc + struct.pack(">H", _crc16_flac(frame_no_crc))
    return b"fLaC" + meta_hdr + streaminfo + frame


def write_minimal_flac(path: Path, *, sample_rate: int = 44100) -> Path:
    """Write a minimal valid ``.flac`` file."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_flac_bytes(sample_rate=sample_rate))
    return p


def _ogg_crc32(data: bytes) -> int:
    crc = 0
    for b in data:
        crc ^= b << 24
        for _ in range(8):
            if crc & 0x80000000:
                crc = ((crc << 1) ^ 0x04C11DB7) & 0xFFFFFFFF
            else:
                crc = (crc << 1) & 0xFFFFFFFF
    return crc


def _build_ogg_page(
    serial: int,
    seq: int,
    granule: int,
    header_type: int,
    packets: Sequence[bytes],
) -> bytes:
    lacing = bytearray()
    payload = bytearray()
    for pkt in packets:
        rem = len(pkt)
        while rem >= 255:
            lacing.append(255)
            rem -= 255
        lacing.append(rem)
        payload.extend(pkt)
    header = struct.pack(
        "<4sBBqIIIB",
        b"OggS",
        0,
        header_type,
        granule,
        serial,
        seq,
        0,
        len(lacing),
    ) + bytes(lacing)
    page = bytearray(header + bytes(payload))
    crc = _ogg_crc32(bytes(page))
    struct.pack_into("<I", page, 22, crc)
    return bytes(page)


def build_minimal_ogg_bytes(sample_rate: int = 44100, channels: int = 1) -> bytes:
    """Build a minimal Ogg Vorbis container stub with valid ``OggS`` CRC-32 pages."""
    serial = 0x41455448
    vorbis_id = (
        b"\x01vorbis"
        + struct.pack("<IBIiiiBB", 0, channels, sample_rate, 0, 128000, 0, 0x88, 1)
    )
    vendor = b"aether-e2e"
    vorbis_comment = b"\x03vorbis" + struct.pack("<I", len(vendor)) + vendor + struct.pack("<IB", 0, 1)
    page0 = _build_ogg_page(serial, 0, 0, 0x02, [vorbis_id])
    page1 = _build_ogg_page(serial, 1, 0, 0x04, [vorbis_comment])
    return page0 + page1


def write_minimal_ogg(path: Path, *, sample_rate: int = 44100, channels: int = 1) -> Path:
    """Write a minimal Ogg Vorbis (``.ogg``) container fixture."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_ogg_bytes(sample_rate=sample_rate, channels=channels))
    return p


def build_minimal_opus_bytes(sample_rate: int = 48000, channels: int = 1) -> bytes:
    """Build a minimal Ogg Opus container with ``OpusHead``, ``OpusTags``, and a silent frame."""
    serial = 0x4F505553
    opus_head = b"OpusHead" + struct.pack("<BBHIhB", 1, channels, 312, sample_rate, 0, 0)
    vendor = b"aether-e2e"
    opus_tags = b"OpusTags" + struct.pack("<I", len(vendor)) + vendor + struct.pack("<I", 0)
    silent_frame = b"\xf8\xff\xfe"
    page0 = _build_ogg_page(serial, 0, 0, 0x02, [opus_head])
    page1 = _build_ogg_page(serial, 1, 0, 0x00, [opus_tags])
    page2 = _build_ogg_page(serial, 2, 960, 0x04, [silent_frame])
    return page0 + page1 + page2


def write_minimal_opus(path: Path, *, sample_rate: int = 48000, channels: int = 1) -> Path:
    """Write a minimal Ogg Opus (``.opus``) file."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(build_minimal_opus_bytes(sample_rate=sample_rate, channels=channels))
    return p


def write_ink_json(path: Path, *, title: str = "E2ENarrative") -> Path:
    """Write a deterministic compiled Inkle ``.ink.json`` story with knots, choices, vars, and tags."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    story = {
        "inkVersion": 21,
        "root": [
            [
                "^Welcome to ",
                {"^->": "start"},
                "\n",
                ["ev", {"VAR?": "quest_started"}, "/ev", {"->": ".^.b", "c": True}, {"b": ["\n", "done", None]}],
                "done",
                {"#f": 5, "#n": "g-0"},
            ],
            "done",
            {
                "start": [
                    "#speaker:Quartermaster",
                    "#quest:q_intro:active",
                    "^The vault gate is sealed. Will you inspect the relay or forge the key?",
                    "\n",
                    ["ev", "str", "^Inspect relay", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "inspect_relay"}, {"#f": 5}]}],
                    ["ev", "str", "^Forge key", "/str", "/ev", {"*": ".^.c-1", "flg": 20}, {"c-1": ["\n", {"->": "forge_key"}, {"#f": 5}]}],
                    {"#f": 5},
                ],
                "inspect_relay": [
                    "#speaker:Quartermaster",
                    "#quest:q_intro:completed",
                    "ev", True, "/ev", {"VAR=": "quest_started", "re": True},
                    "^Relay power restored.",
                    "\n",
                    "done",
                ],
                "forge_key": [
                    "#speaker:Quartermaster",
                    "#quest:q_intro:completed",
                    "^Key forged at the foundry.",
                    "\n",
                    "done",
                ],
                "global decl": [
                    "ev", False, {"VAR=": "quest_started"}, "str", f"^{title}", "/str", {"VAR=": "story_title"}, "/ev", "end", None
                ],
            },
        ],
        "listDefs": {},
    }
    p.write_text(json.dumps(story, indent=2), encoding="utf-8")
    return p


def write_yarn_script(path: Path, *, title: str = "Start") -> Path:
    """Write a deterministic Yarn Spinner ``.yarn`` dialogue script."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    content = (
        f"title: {title}\n"
        "tags: quest_intro speaker_quartermaster\n"
        "---\n"
        "<<declare $reputation = 0>>\n"
        "Quartermaster: The outpost shields are offline.\n"
        "-> Restore power at the relay\n"
        "    <<set $reputation = $reputation + 1>>\n"
        "    Quartermaster: Power is back online.\n"
        "    <<jump RelayOnline>>\n"
        "-> Request salvage supplies\n"
        "    Quartermaster: Take these alloy plates.\n"
        "===\n"
        "title: RelayOnline\n"
        "tags: quest_complete\n"
        "---\n"
        "Quartermaster: Gate unlocked. Safe travels.\n"
        "===\n"
    )
    p.write_text(content, encoding="utf-8")
    return p


def write_trenchbroom_map(path: Path) -> Path:
    """Write a deterministic Quake/Valve 220 TrenchBroom ``.map`` level fixture."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    content = (
        '// Game: Quake\n'
        '// Format: Valve\n'
        '{\n'
        '"classname" "worldspawn"\n'
        '"mapversion" "220"\n'
        '"message" "Aether E2E Greybox Arena"\n'
        '// brush 0 (floor slab -128..128 x -128..128 x -16..0)\n'
        '{\n'
        '( -128 -128 0 ) ( -128 128 0 ) ( 128 -128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n'
        '( -128 -128 -16 ) ( 128 -128 -16 ) ( -128 128 -16 ) __TB_empty [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n'
        '( -128 -128 -16 ) ( -128 128 -16 ) ( -128 -128 0 ) __TB_empty [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n'
        '( 128 128 -16 ) ( 128 -128 -16 ) ( 128 128 0 ) __TB_empty [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n'
        '( -128 128 -16 ) ( 128 128 -16 ) ( -128 128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n'
        '( 128 -128 -16 ) ( -128 -128 -16 ) ( 128 -128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n'
        '}\n'
        '}\n'
        '{\n'
        '"classname" "info_player_start"\n'
        '"origin" "0 0 32"\n'
        '"angle" "90"\n'
        '}\n'
        '{\n'
        '"classname" "light"\n'
        '"origin" "0 0 128"\n'
        '"light" "300"\n'
        '}\n'
    )
    p.write_text(content, encoding="utf-8")
    return p


def write_ldtk_json(path: Path) -> Path:
    """Write a deterministic LDtk 1.5 JSON project fixture with tiles and entities."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "__header__": {"fileType": "LDtk Project JSON", "app": "LDtk", "schema": "https://ldtk.io/files/JSON_SCHEMA.json"},
        "jsonVersion": "1.5.3",
        "worldLayout": "Free",
        "worldGridWidth": 256,
        "worldGridHeight": 256,
        "defaultGridSize": 16,
        "defs": {
            "layers": [
                {"identifier": "Collisions", "type": "IntGrid", "uid": 1, "gridSize": 16, "intGridValues": [{"value": 1, "identifier": "Wall", "color": "#444444"}]},
                {"identifier": "Entities", "type": "Entities", "uid": 2, "gridSize": 16},
            ],
            "entities": [{"identifier": "PlayerSpawn", "uid": 10, "width": 16, "height": 16, "color": "#00FF88"}],
            "tilesets": [],
        },
        "levels": [
            {
                "identifier": "Level_0",
                "uid": 100,
                "worldX": 0,
                "worldY": 0,
                "pxWid": 128,
                "pxHei": 128,
                "layerInstances": [
                    {
                        "__identifier": "Collisions",
                        "__type": "IntGrid",
                        "__cWid": 8,
                        "__cHei": 8,
                        "__gridSize": 16,
                        "intGridCsv": [
                            1, 1, 1, 1, 1, 1, 1, 1,
                            1, 0, 0, 0, 0, 0, 0, 1,
                            1, 0, 0, 0, 0, 0, 0, 1,
                            1, 0, 0, 1, 1, 0, 0, 1,
                            1, 0, 0, 0, 0, 0, 0, 1,
                            1, 0, 0, 0, 0, 0, 0, 1,
                            1, 0, 0, 0, 0, 0, 0, 1,
                            1, 1, 1, 1, 1, 1, 1, 1,
                        ],
                        "entityInstances": [],
                    },
                    {
                        "__identifier": "Entities",
                        "__type": "Entities",
                        "__cWid": 8,
                        "__cHei": 8,
                        "__gridSize": 16,
                        "intGridCsv": [],
                        "entityInstances": [
                            {
                                "__identifier": "PlayerSpawn",
                                "__grid": [2, 2],
                                "px": [32, 32],
                                "width": 16,
                                "height": 16,
                                "fieldInstances": [],
                            }
                        ],
                    },
                ],
            }
        ],
    }
    p.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return p


def write_tiled_tmj(path: Path) -> Path:
    """Write a deterministic Tiled ``.tmj`` JSON map with tilelayer and objectgroup."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "compressionlevel": -1,
        "height": 4,
        "infinite": False,
        "layers": [
            {
                "data": [1, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 1],
                "height": 4,
                "id": 1,
                "name": "Ground",
                "opacity": 1,
                "type": "tilelayer",
                "visible": True,
                "width": 4,
                "x": 0,
                "y": 0,
            },
            {
                "draworder": "topdown",
                "id": 2,
                "name": "Spawns",
                "objects": [
                    {
                        "height": 16,
                        "id": 1,
                        "name": "PlayerStart",
                        "point": True,
                        "rotation": 0,
                        "type": "spawn",
                        "visible": True,
                        "width": 16,
                        "x": 48,
                        "y": 48,
                    }
                ],
                "opacity": 1,
                "type": "objectgroup",
                "visible": True,
                "x": 0,
                "y": 0,
            },
        ],
        "nextlayerid": 3,
        "nextobjectid": 2,
        "orientation": "orthogonal",
        "renderorder": "right-down",
        "tiledversion": "1.10.2",
        "tileheight": 32,
        "tilesets": [{"firstgid": 1, "name": "greybox", "tilecount": 4, "tileheight": 32, "tilewidth": 32, "columns": 2}],
        "tilewidth": 32,
        "type": "map",
        "version": "1.10",
        "width": 4,
    }
    p.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return p


def _png_chunk(chunk_type: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(chunk_type + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + chunk_type + data + struct.pack(">I", crc)


def build_png_bytes(
    width: int,
    height: int,
    *,
    color_type: int,
    bit_depth: int,
    rows: Sequence[bytes],
) -> bytes:
    """Encode raw scanlines (without filter byte) into a valid PNG using stdlib ``zlib`` + ``struct``."""
    if len(rows) != height:
        raise ValueError(f"Expected {height} scanline rows, got {len(rows)}")
    ihdr = struct.pack(">IIBBBBB", width, height, bit_depth, color_type, 0, 0, 0)
    raw = bytearray()
    for row in rows:
        raw.append(0)  # Filter type 0 (None)
        raw.extend(row)
    idat = zlib.compress(bytes(raw), level=6)
    return b"\x89PNG\r\n\x1a\n" + _png_chunk(b"IHDR", ihdr) + _png_chunk(b"IDAT", idat) + _png_chunk(b"IEND", b"")


def build_minimal_rgba_png_bytes(
    width: int = 4,
    height: int = 4,
    rgba: tuple[int, int, int, int] = (200, 120, 60, 255),
) -> bytes:
    """Build a minimal 8-bit RGBA PNG image."""
    row = bytes(rgba) * width
    return build_png_bytes(width, height, color_type=6, bit_depth=8, rows=[row] * height)


def write_heightfield_png16(path: Path, *, width: int = 16, height: int = 16) -> Path:
    """Write a deterministic 16-bit grayscale PNG heightfield (``color_type=0, bit_depth=16``)."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    rows: list[bytes] = []
    cx = (width - 1) * 0.5
    cy = (height - 1) * 0.5
    max_r = max(1.0, math.hypot(cx, cy))
    for y in range(height):
        row = bytearray()
        for x in range(width):
            dist = math.hypot(x - cx, y - cy) / max_r
            elev = max(0.0, 1.0 - dist)
            sample = int(round(elev * 65535.0))
            row.extend(struct.pack(">H", sample))
        rows.append(bytes(row))
    p.write_bytes(build_png_bytes(width, height, color_type=0, bit_depth=16, rows=rows))
    return p


def write_splatmap_rgba_png(path: Path, *, width: int = 16, height: int = 16) -> Path:
    """Write a deterministic 8-bit RGBA terrain splatmap PNG (channels sum to 255 per texel)."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    rows: list[bytes] = []
    for y in range(height):
        row = bytearray()
        for x in range(width):
            if y < height // 2:
                px = (200, 55, 0, 0) if x < width // 2 else (40, 215, 0, 0)
            else:
                px = (0, 35, 220, 0) if x < width // 2 else (0, 0, 55, 200)
            row.extend(bytes(px))
        rows.append(bytes(row))
    p.write_bytes(build_png_bytes(width, height, color_type=6, bit_depth=8, rows=rows))
    return p


def build_ai_provenance_dict(
    *,
    origin: str = "ai_assisted",
    provider: str = "comfyui_local",
    model: str = "sdxl-pbr-1.0",
    prompt: str = "weathered stone wall albedo and normal",
    human_authored_ratio: float = 0.65,
    human_edits: Sequence[str] = ("uv_layout", "material_tuning"),
    disclose_steam: bool = True,
) -> dict[str, Any]:
    """Build a deterministic ``ai_provenance`` metadata block for ``.aether.meta`` and provenance tests."""
    prompt_hash = hashlib.sha256(prompt.encode("utf-8")).hexdigest()
    return {
        "origin": origin,
        "ai_generated": origin != "human_only",
        "provider": provider,
        "model": model,
        "prompt_hash": prompt_hash,
        "human_authored_ratio": float(human_authored_ratio),
        "human_edits": list(human_edits),
        "disclose_steam": bool(disclose_steam),
    }


def write_aether_meta(
    path: Path,
    *,
    asset_id: str | None = None,
    kind: str = "mesh",
    source_hash: str | None = None,
    import_settings: dict[str, Any] | None = None,
    ai_provenance: dict[str, Any] | None = None,
) -> Path:
    """Write a deterministic ``<asset>.aether.meta`` JSON sidecar with a 128-bit UUID v4."""
    p = Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    resolved_id = asset_id or str(uuid.uuid4())
    resolved_hash = source_hash or hashlib.sha256(p.name.encode("utf-8")).hexdigest()
    doc: dict[str, Any] = {
        "schema_version": 1,
        "asset_id": resolved_id,
        "kind": kind,
        "source_hash": resolved_hash,
        "import_settings": import_settings if import_settings is not None else {"scale": 1.0, "generate_lods": True},
    }
    if ai_provenance is not None:
        doc["ai_provenance"] = ai_provenance
    p.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    return p


def write_ai_provenance_fixture(
    path: Path,
    *,
    asset_id: str | None = None,
    kind: str = "texture",
    origin: str = "ai_assisted",
    provider: str = "comfyui_local",
    human_authored_ratio: float = 0.65,
) -> Path:
    """Write an ``.aether.meta`` sidecar populated with Steam/USCO ``ai_provenance`` metadata."""
    prov = build_ai_provenance_dict(
        origin=origin,
        provider=provider,
        human_authored_ratio=human_authored_ratio,
    )
    return write_aether_meta(
        path,
        asset_id=asset_id,
        kind=kind,
        ai_provenance=prov,
    )
