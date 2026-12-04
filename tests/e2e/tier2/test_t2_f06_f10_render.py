"""Tier 2 boundary, edge, and negative E2E tests for Features F6–F10 (Rendering Pipeline)."""

from __future__ import annotations

import json
import math
import struct
from pathlib import Path
from typing import Any

from fixtures.generators import write_minimal_glb
from lib.clients import HostProcess, HostRpcError
from lib.inspectors import verify_apak_v1_checksums
from lib.registry import E2EContext, SkipPendingImpl, e2e_test


def _assert_all_finite(obj: Any, *, path: str = "root") -> None:
    if isinstance(obj, bool):
        return
    if isinstance(obj, (int, float)):
        assert math.isfinite(float(obj)), f"Non-finite number at {path}: {obj!r}"
        return
    if isinstance(obj, dict):
        for k, v in obj.items():
            _assert_all_finite(v, path=f"{path}.{k}")
    elif isinstance(obj, (list, tuple)):
        for i, v in enumerate(obj):
            _assert_all_finite(v, path=f"{path}[{i}]")


def _resolve_material_graph_tool(ctx: E2EContext) -> str:
    for candidate in ("native_compile_material", "native_compile_material_graph", "native_material_graph"):
        if candidate in ctx.caps.tools:
            return candidate
    for t in sorted(ctx.caps.tools):
        if "material_graph" in t or "mat_graph" in t:
            return t
    raise SkipPendingImpl("requires material graph compiler tool in ctx.caps.tools")


def _write_grid_obj(path: Path, side: int = 16) -> Path:
    """Write a deterministic subdivided grid OBJ (2 * side^2 triangles) for LOD testing."""
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = ["# Grid OBJ for LOD boundary tests"]
    for z in range(side + 1):
        for x in range(side + 1):
            lines.append(f"v {float(x):.3f} 0.0 {float(z):.3f}")
    for z in range(side + 1):
        for x in range(side + 1):
            lines.append(f"vt {x / side:.4f} {z / side:.4f}")
    lines.append("vn 0.0 1.0 0.0")
    stride = side + 1
    for z in range(side):
        for x in range(side):
            i = z * stride + x + 1
            a, b, c, d = i, i + stride, i + 1, i + stride + 1
            lines.append(f"f {a}/{a}/1 {b}/{b}/1 {c}/{c}/1")
            lines.append(f"f {c}/{c}/1 {b}/{b}/1 {d}/{d}/1")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def _build_degenerate_zero_area_glb(path: Path) -> Path:
    """Build a valid glTF 2.0 GLB containing a zero-area collapsed triangle."""
    positions = struct.pack("<9f", 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
    normals = struct.pack("<9f", 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0)
    indices = struct.pack("<3H", 0, 1, 2) + b"\x00\x00"
    bin_chunk = positions + normals + indices
    gltf_json = {
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "ZeroAreaNode", "mesh": 0}],
        "meshes": [
            {
                "name": "ZeroAreaMesh",
                "primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "mode": 4}],
            }
        ],
        "buffers": [{"byteLength": len(bin_chunk)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 72, "byteLength": 6, "target": 34963},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [0, 0, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR"},
        ],
    }
    json_bytes = json.dumps(gltf_json, separators=(",", ":")).encode("utf-8")
    pad = (4 - (len(json_bytes) % 4)) % 4
    json_padded = json_bytes + (b" " * pad)
    total_len = 12 + 8 + len(json_padded) + 8 + len(bin_chunk)
    header = struct.pack("<4sII", b"glTF", 2, total_len)
    c0 = struct.pack("<I4s", len(json_padded), b"JSON")
    c1 = struct.pack("<I4s", len(bin_chunk), b"BIN\x00")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(header + c0 + json_padded + c1 + bin_chunk)
    return path


# ---------------------------------------------------------------------------
# F6: GPU-Driven Virtualized Geometry (5 tests: 3 LIVE, 2 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F06-01",
    tier=2,
    features=["F6"],
    title="Degenerate zero-vertex and zero-triangle OBJ/glTF imports fail cleanly without GPU crash",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f06_01_degenerate_empty_mesh_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        empty_obj = iso.work / "empty.obj"
        empty_obj.write_text("# empty obj\n", encoding="utf-8")

        no_faces_obj = iso.work / "verts_only.obj"
        no_faces_obj.write_text("v 0 0 0\nv 1 0 0\nv 0 1 0\n", encoding="utf-8")

        empty_gltf = iso.work / "empty_mesh.gltf"
        empty_gltf.write_text(
            json.dumps(
                {
                    "asset": {"version": "2.0"},
                    "scene": 0,
                    "scenes": [{"nodes": [0]}],
                    "nodes": [{"name": "EmptyNode"}],
                }
            ),
            encoding="utf-8",
        )

        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for bad_mesh, expected_substr in (
                (empty_obj, "no faces or vertices"),
                (no_faces_obj, "no faces or vertices"),
                (empty_gltf, "no triangle meshes"),
            ):
                try:
                    host.client.call("native_import_asset", {"path": str(bad_mesh)})
                    raise AssertionError(f"Expected error importing {bad_mesh.name}")
                except HostRpcError as exc:
                    assert expected_substr in str(exc).lower(), f"{bad_mesh.name}: {exc}"

            # Renderer must remain healthy after empty-mesh import errors
            rf = host.client.call("native_render_frame", {"frames": 1})
            assert rf["frames"] == 1 and "protocol" in host.client.health()


@e2e_test(
    id="T2-F06-02",
    tier=2,
    features=["F6"],
    title="Non-manifold, zero-area, and NaN vertex positions in OBJ/GLB do not cause GPU device loss",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f06_02_nan_and_zero_area_geometry_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        nan_obj = iso.work / "nan_verts.obj"
        nan_obj.write_text(
            "v NaN 0.0 0.0\n"
            "v 1.0 0.0 0.0\n"
            "v 0.0 1.0 0.0\n"
            "f 1 2 3\n",
            encoding="utf-8",
        )
        zero_glb = _build_degenerate_zero_area_glb(iso.work / "zero_area.glb")

        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            # NaN OBJ: either cleanly rejected OR imported with finite sanitized bounds (never crash/device loss)
            try:
                nan_res = host.client.call("native_import_asset", {"path": str(nan_obj)})
                imported = nan_res.get("imported", {})
                bmin = imported.get("bounds_min", [0.0, 0.0, 0.0])
                bmax = imported.get("bounds_max", [0.0, 0.0, 0.0])
                assert all(math.isfinite(float(v)) for v in (*bmin, *bmax)), nan_res
            except HostRpcError as exc:
                assert str(exc), "Expected diagnostic message if NaN rejected"

            rf1 = host.client.call("native_render_frame", {"frames": 1})
            assert rf1["frames"] == 1

            # Zero-area triangle GLB must import and render without NaN/hang
            zero_res = host.client.call("native_import_asset", {"path": str(zero_glb)})
            assert zero_res["imported"]["triangles"] == 1, zero_res
            rf2 = host.client.call("native_render_frame", {"frames": 1})
            assert rf2["frames"] == 1

            # Optional visbuffer diagnostic check when M2/M3 capture_diagnostic is available
            if ctx.caps.has_capture_diagnostic:
                cap = host.client.call("capture_diagnostic", {"mode": "beauty"})
                assert cap.get("ok") is True, cap

            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F06-03",
    tier=2,
    features=["F6"],
    title="native_generate_lod rejects missing scene and clamps target_ratio=0.0 and target_ratio=2.0",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f06_03_generate_lod_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        grid_obj = _write_grid_obj(iso.work / "lod_grid.obj", side=16)
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_generate_lod", {"target_ratio": 0.4})
                raise AssertionError("native_generate_lod without loaded scene must fail")
            except HostRpcError as exc:
                assert "no imported scene is currently loaded" in str(exc).lower(), str(exc)

            imp = host.client.call("native_import_asset", {"path": str(grid_obj)})
            orig_tris = int(imp["imported"]["triangles"])
            assert orig_tris == 512, imp

            # target_ratio=2.0 clamps to 1.0 (>= 0.99 keeps full triangle count)
            lod_full = host.client.call("native_generate_lod", {"target_ratio": 2.0})
            assert lod_full["after_triangles"] == orig_tris, lod_full

            # target_ratio=0.0 clamps to 0.05 and decimates meaningfully without emptying mesh
            lod_min = host.client.call("native_generate_lod", {"target_ratio": 0.0})
            assert 0 < int(lod_min["after_triangles"]) < orig_tris, lod_min


@e2e_test(
    id="T2-F06-04",
    tier=2,
    features=["F6"],
    title="2-pass Hi-Z and visibility buffer handle empty scene and extreme near/far planes",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M2",
)
def test_t2_f06_04_visbuffer_hiz_empty_and_extreme_planes(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            host.client.call(
                "native_render_config",
                {
                    "camera": {
                        "eye": [0.0, 2.0, 5.0],
                        "target": [0.0, 0.0, 0.0],
                        "fovy_deg": 60.0,
                        "znear": 0.001,
                        "zfar": 100000.0,
                    }
                },
            )
            cap = host.client.call("capture_diagnostic", {"mode": "depth"})
            assert cap.get("ok") is True, cap
            _assert_all_finite(cap)
            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F06-05",
    tier=2,
    features=["F6"],
    title="Extreme lod_bias (-100/+100) and zero-extent bounding box culling remain finite without NaN",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M2",
)
def test_t2_f06_05_extreme_lod_bias_and_zero_bbox_culling(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        zero_glb = _build_degenerate_zero_area_glb(iso.work / "zero_extent.glb")
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            host.client.call("native_import_asset", {"path": str(zero_glb)})
            for bias in (-100.0, 100.0):
                host.client.call("native_render_config", {"lod_bias": bias})
                cap = host.client.call("capture_diagnostic", {"mode": "wireframe"})
                assert cap.get("ok") is True, cap
                _assert_all_finite(cap)
            assert "protocol" in host.client.health()


# ---------------------------------------------------------------------------
# F7: Bindless Virtual Texturing (5 tests: 3 LIVE, 2 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F07-01",
    tier=2,
    features=["F7"],
    title="native_cook_and_package clamps texture_dim to [16,256] aligned to multiples of 4 with 4x BC7 ratio",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f07_01_cook_texture_dim_clamping_and_bc7_alignment(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            cases = [
                (0, 16),
                (15, 16),
                (17, 16),
                (19, 16),
                (20, 20),
                (257, 256),
                (500, 256),
            ]
            for requested, expected in cases:
                out_dir = iso.cook_out / f"cook_dim_{requested}"
                res = host.client.call(
                    "native_cook_and_package",
                    {"output_dir": str(out_dir), "texture_dim": requested},
                )
                assert res["ok"] is True and res["verified"] is True, res
                expected_uncompressed = 3 * (expected * expected * 4)
                assert res["vram_uncompressed_bytes"] == expected_uncompressed, (
                    f"dim={requested} -> expected {expected} ({expected_uncompressed}B), got {res}"
                )
                assert abs(float(res["vram_savings_ratio"]) - 4.0) < 1e-6, res
                apak_path = Path(res["apak_path"])
                assert apak_path.is_file()
                ok_chk, errs = verify_apak_v1_checksums(apak_path)
                assert ok_chk, errs


@e2e_test(
    id="T2-F07-02",
    tier=2,
    features=["F7"],
    title="native_spawn_photoreal_item clamps texture_dim [32,512] and rejects unknown material",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f07_02_spawn_photoreal_item_clamping_and_unknown_mat(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            res_lo = host.client.call(
                "native_spawn_photoreal_item",
                {"material": "weathered_timber", "texture_dim": 1},
            )
            assert res_lo["texture_dim"] == 32, res_lo
            assert res_lo["albedo_bytes"] == 32 * 32 * 4, res_lo

            res_hi = host.client.call(
                "native_spawn_photoreal_item",
                {"material": "weathered_timber", "texture_dim": 2048},
            )
            assert res_hi["texture_dim"] == 512, res_hi
            assert res_hi["albedo_bytes"] == 512 * 512 * 4, res_hi

            try:
                host.client.call("native_spawn_photoreal_item", {"material": "unobtanium_99"})
                raise AssertionError("Unknown photoreal material must fail")
            except HostRpcError as exc:
                assert "unknown photoreal material" in str(exc).lower(), str(exc)


@e2e_test(
    id="T2-F07-03",
    tier=2,
    features=["F7"],
    title="Corrupt or truncated PNG and HDR texture payloads fail cleanly during import",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f07_03_corrupt_png_and_hdr_texture_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        # Case 1: glTF referencing a corrupt PNG file
        dir_png = iso.work / "corrupt_png_pack"
        dir_png.mkdir(parents=True, exist_ok=True)
        (dir_png / "bad_albedo.png").write_bytes(b"\x89PNG\r\n\x1a\nCORRUPT_PNG_PAYLOAD")
        gltf_png = dir_png / "mesh.gltf"
        gltf_png.write_text(
            json.dumps(
                {
                    "asset": {"version": "2.0"},
                    "images": [{"uri": "bad_albedo.png"}],
                }
            ),
            encoding="utf-8",
        )

        # Case 2: texture-only pack dir containing truncated Radiance HDR
        dir_hdr = iso.work / "corrupt_hdr_pack"
        dir_hdr.mkdir(parents=True, exist_ok=True)
        (dir_hdr / "sky_broken.hdr").write_bytes(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 16 +X 16\n\x00\x01")

        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_import_asset", {"path": str(gltf_png)})
                raise AssertionError("Corrupt PNG in glTF must fail")
            except HostRpcError as exc:
                assert any(k in str(exc).lower() for k in ("unsupported", "decode", "png", "image")), str(exc)

            try:
                host.client.call("native_import_pack", {"path": str(dir_hdr)})
                raise AssertionError("Truncated HDR in pack must fail")
            except HostRpcError as exc:
                assert any(k in str(exc).lower() for k in ("unsupported", "decode", "hdr", "image")), str(exc)

            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F07-04",
    tier=2,
    features=["F7"],
    title="Bindless virtual texturing evicts LRU pages cleanly under minimal VRAM budget pressure",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M2",
)
def test_t2_f07_04_vtex_minimal_vram_budget_eviction(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            glb = write_minimal_glb(iso.work / "vtex_prop.glb")
            host.client.call("native_import_asset", {"path": str(glb)})
            if "native_vtex_config" in ctx.caps.tools:
                cfg = host.client.call("native_vtex_config", {"vram_budget_mb": 1})
                assert cfg.get("ok") is True, cfg
            host.client.call("native_render_config", {"vtex_budget_mb": 1})
            for _ in range(4):
                cap = host.client.call("capture_diagnostic", {"mode": "albedo"})
                assert cap.get("ok") is True, cap
                _assert_all_finite(cap)
            prof = host.client.call("native_live_profiler", {})
            assert prof.get("ok") is True, prof
            _assert_all_finite(prof)
            if "vtex_resident_mb" in prof and "vtex_budget_mb" in prof:
                assert float(prof["vtex_resident_mb"]) <= float(prof["vtex_budget_mb"]), prof
            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F07-05",
    tier=2,
    features=["F7"],
    title="Invalid or out-of-range UDIM tile coordinates (999, 1000, 9999) are rejected or fall back safely",
    requires=("has_host", "tool:native_vtex_bind_udim"),
    milestone="M2",
)
def test_t2_f07_05_vtex_invalid_udim_tile_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for bad_tile in (999, 1000, 9999):
                try:
                    res = host.client.call("native_vtex_bind_udim", {"tile": bad_tile})
                    assert res.get("fallback") is True or res.get("ok") is False, res
                except HostRpcError as exc:
                    msg = str(exc).lower()
                    assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                    assert any(k in msg for k in ("udim", "tile", "range", "invalid", "out of bounds")), str(exc)
            assert "protocol" in host.client.health()


# ---------------------------------------------------------------------------
# F8: GPU Skinning, 52 ARKit Blendshapes & Dynamic BLAS Refit (5 tests: 2 LIVE, 3 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F08-01",
    tier=2,
    features=["F8"],
    title="52 ARKit FACS channels reject unknown names and clamp weights to [0.0, 1.0]",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f08_01_facs_blendshape_extremes_and_unknown_channel(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            # 1) Unknown single channel rejected
            try:
                host.client.call(
                    "native_anim_editor",
                    {"action": "set_facs", "channel": "unknownFACS_99", "weight": 0.5},
                )
                raise AssertionError("Unknown FACS channel must raise HostRpcError")
            except HostRpcError as exc:
                assert "unknown facs channel" in str(exc).lower(), str(exc)

            # 2) Upper clamp > 1.0 -> 1.0
            res_hi = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "channel": "jawOpen", "weight": 3.5},
            )
            jaw_hi = [c for c in res_hi.get("active_facs", []) if c["channel"] == "jawOpen"]
            assert len(jaw_hi) == 1 and abs(float(jaw_hi[0]["weight"]) - 1.0) < 1e-5, res_hi

            # 3) Lower clamp < 0.0 -> 0.0
            res_lo = host.client.call(
                "native_anim_editor",
                {"action": "set_facs", "channel": "jawOpen", "weight": -0.5},
            )
            jaw_lo = [c for c in res_lo.get("active_facs", []) if c["channel"] == "jawOpen"]
            assert len(jaw_lo) == 0 or abs(float(jaw_lo[0]["weight"]) - 0.0) < 1e-5, res_lo

            # 4) Batch weights map in native_character_ai ignores unknown & clamps valid
            cai = host.client.call(
                "native_character_ai",
                {"facs": {"jawOpen": 2.5, "nonExistentChannel": 0.9}},
            )
            assert cai["ok"] is True and cai["active_facs_channels"] >= 1, cai


@e2e_test(
    id="T2-F08-02",
    tier=2,
    features=["F8"],
    title="Wrong morph target count (51 or 53 instead of 52) on SkeletonPoseRef is rejected cleanly",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f08_02_wrong_morph_weight_count_rejected(ctx: E2EContext) -> None:
    skin_tool = next(
        (t for t in ("native_upload_skinning", "upload_skinning_frame") if t in ctx.caps.tools),
        None,
    )
    if skin_tool is None:
        raise SkipPendingImpl("requires tool:native_upload_skinning or tool:upload_skinning_frame")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for bad_count in (51, 53):
                bad_weights = [0.0] * bad_count
                try:
                    host.client.call(
                        skin_tool,
                        {"entity_id": 1, "bones": [], "morph_weights": bad_weights},
                    )
                    raise AssertionError(f"Expected length mismatch error for {bad_count} morph weights")
                except HostRpcError as exc:
                    msg = str(exc).lower()
                    assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                    assert any(k in msg for k in ("52", "morph", "length", "mismatch", "weight")), str(exc)


@e2e_test(
    id="T2-F08-03",
    tier=2,
    features=["F8"],
    title="Animation editor rejects out-of-bounds bone indices and safely retargets empty bone lists",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f08_03_skeleton_oob_bone_and_empty_retarget(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for act in ("set_keyframe", "delete_keyframe"):
                for bad_bone in ("9999", "nonexistent_bone"):
                    try:
                        host.client.call(
                            "native_anim_editor",
                            {"action": act, "bone": bad_bone, "time": 0.1},
                        )
                        raise AssertionError(f"{act} with bone='{bad_bone}' must fail")
                    except HostRpcError as exc:
                        assert "unknown bone" in str(exc).lower(), str(exc)

            ret_empty = host.client.call(
                "native_anim_editor",
                {"action": "retarget", "source_bones": []},
            )
            assert ret_empty["ok"] is True, ret_empty
            assert ret_empty["mapped_count"] == 0, ret_empty
            assert ret_empty["unmapped_bones"] == [], ret_empty


@e2e_test(
    id="T2-F08-04",
    tier=2,
    features=["F8"],
    title="Degenerate zero-scale bone matrix during GPU skinning + BLAS AllowUpdate refit stays stable",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M2",
)
def test_t2_f08_04_degenerate_zero_scale_bone_blas_refit(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            zero_mat = [[0.0, 0.0, 0.0, 0.0]] * 3 + [[0.0, 0.0, 0.0, 1.0]]
            host.client.call(
                "native_anim_editor",
                {"action": "set_keyframe", "bone": "0", "time": 0.0, "scale": [0.0, 0.0, 0.0]},
            )
            ev = host.client.call("native_anim_editor", {"action": "evaluate", "time_s": 0.0})
            assert ev.get("ok") is True, ev
            _assert_all_finite(ev)
            skin_tool = next(
                (t for t in ("native_upload_skinning", "upload_skinning_frame") if t in ctx.caps.tools),
                None,
            )
            if skin_tool is not None:
                skin_res = host.client.call(
                    skin_tool,
                    {"entity_id": 1, "bones": [zero_mat], "morph_weights": [0.0] * 52},
                )
                _assert_all_finite(skin_res)
            cap = host.client.call("capture_diagnostic", {"mode": "beauty"})
            assert cap.get("ok") is True, cap
            _assert_all_finite(cap)
            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F08-05",
    tier=2,
    features=["F8"],
    title="Skinning frame upload for missing or deleted EntityId returns error or safe no-op",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f08_05_skinning_upload_unknown_entity(ctx: E2EContext) -> None:
    skin_tool = next(
        (t for t in ("native_upload_skinning", "upload_skinning_frame") if t in ctx.caps.tools),
        None,
    )
    if skin_tool is None:
        raise SkipPendingImpl("requires tool:native_upload_skinning or tool:upload_skinning_frame")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                res = host.client.call(
                    skin_tool,
                    {"entity_id": 99999999, "bones": [], "morph_weights": [0.0] * 52},
                )
                assert res.get("ok") is False or res.get("skipped") is True, res
            except HostRpcError as exc:
                msg = str(exc).lower()
                assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                assert any(k in msg for k in ("not found", "unknown entity", "missing", "entity")), str(exc)
            assert "protocol" in host.client.health()


# ---------------------------------------------------------------------------
# F9: Node-Based Material Graph Compiler (5 tests: 1 LIVE, 4 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F09-01",
    tier=2,
    features=["F9"],
    title="native_ultra_render_config rejects invalid tone_map and clamps path-tracing/post bounds",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f09_01_ultra_render_config_tone_map_and_clamping(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_ultra_render_config", {"tone_map": "sepia"})
                raise AssertionError("Invalid tone_map 'sepia' must fail")
            except HostRpcError as exc:
                assert "invalid tone_map" in str(exc).lower(), str(exc)

            lo = host.client.call(
                "native_ultra_render_config",
                {
                    "pt_bounces": 0,
                    "pt_spp": 0,
                    "vol_density": -1.0,
                    "agx_punch": 0.1,
                    "bloom_intensity": -1.0,
                },
            )
            assert lo["pt_bounces"] == 1 and lo["pt_spp"] == 1, lo
            assert abs(float(lo["vol_density"]) - 0.0) < 1e-6, lo
            assert abs(float(lo["agx_punch"]) - 0.85) < 1e-5, lo
            assert abs(float(lo["bloom_intensity"]) - 0.0) < 1e-6, lo

            hi = host.client.call(
                "native_ultra_render_config",
                {
                    "pt_bounces": 99,
                    "pt_spp": 99,
                    "vol_density": 5.0,
                    "agx_punch": 5.0,
                    "bloom_intensity": 99.0,
                },
            )
            assert hi["pt_bounces"] == 8 and hi["pt_spp"] == 8, hi
            assert abs(float(hi["vol_density"]) - 0.25) < 1e-5, hi
            assert abs(float(hi["agx_punch"]) - 1.35) < 1e-5, hi
            assert abs(float(hi["bloom_intensity"]) - 2.0) < 1e-5, hi


@e2e_test(
    id="T2-F09-02",
    tier=2,
    features=["F9"],
    title="Material graph compiler rejects cyclic node graphs (A -> B -> A)",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f09_02_material_graph_cycle_detection(ctx: E2EContext) -> None:
    tool = _resolve_material_graph_tool(ctx)

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            cyclic_graph = {
                "nodes": [{"id": 1, "kind": "Add"}, {"id": 2, "kind": "Mul"}, {"id": 3, "kind": "OutputPbr"}],
                "edges": [
                    {"from_node": 1, "from_slot": "out", "to_node": 2, "to_slot": "a"},
                    {"from_node": 2, "from_slot": "out", "to_node": 1, "to_slot": "b"},
                    {"from_node": 2, "from_slot": "out", "to_node": 3, "to_slot": "base_color"},
                ],
            }
            try:
                host.client.call(tool, {"graph": cyclic_graph})
                raise AssertionError("Cyclic material graph must be rejected")
            except HostRpcError as exc:
                msg = str(exc).lower()
                assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                assert any(k in msg for k in ("cycle", "cyclic", "dag", "loop")), str(exc)


@e2e_test(
    id="T2-F09-03",
    tier=2,
    features=["F9"],
    title="Material graph compiler rejects missing output terminal and unknown node kinds",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f09_03_material_graph_missing_output_and_unknown_node(ctx: E2EContext) -> None:
    tool = _resolve_material_graph_tool(ctx)

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for bad_graph in (
                {"nodes": [{"id": 1, "kind": "Constant3"}], "edges": []},
                {"nodes": [{"id": 1, "kind": "EvilUnknownShaderNode"}, {"id": 2, "kind": "OutputPbr"}], "edges": []},
            ):
                try:
                    host.client.call(tool, {"graph": bad_graph})
                    raise AssertionError(f"Expected rejection for malformed graph: {bad_graph}")
                except HostRpcError as exc:
                    msg = str(exc).lower()
                    assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                    assert any(k in msg for k in ("output", "unknown", "missing", "node")), str(exc)


@e2e_test(
    id="T2-F09-04",
    tier=2,
    features=["F9"],
    title="Material graph compiler rejects port type mismatches and WGSL/HLSL identifier injection",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f09_04_material_graph_type_mismatch_and_shader_injection(ctx: E2EContext) -> None:
    tool = _resolve_material_graph_tool(ctx)

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            inj_graph = {
                "name": "bad; } @fragment fn evil() { return; //",
                "nodes": [{"id": 1, "kind": "ConstantVec3"}, {"id": 2, "kind": "OutputPbr"}],
                "edges": [{"from_node": 1, "from_slot": "xyz", "to_node": 2, "to_slot": "roughness"}],
            }
            try:
                res = host.client.call(tool, {"graph": inj_graph, "targets": ["wgsl", "hlsl"]})
                wgsl = str(res.get("wgsl", ""))
                hlsl = str(res.get("hlsl", ""))
                assert res.get("ok") is False or (
                    bool(wgsl) and "@fragment fn evil()" not in wgsl and "@fragment fn evil()" not in hlsl
                ), f"Unsafe or missing shader output: {res!r}"
            except HostRpcError as exc:
                msg = str(exc).lower()
                assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                assert any(k in msg for k in ("type", "mismatch", "invalid", "identifier")), str(exc)


@e2e_test(
    id="T2-F09-05",
    tier=2,
    features=["F9"],
    title="Material graph clamps or rejects invalid SSS/hair/clearcoat/water roughness<0 and ior<=0 bounds",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f09_05_material_graph_sss_hair_ior_bounds(ctx: E2EContext) -> None:
    tool = _resolve_material_graph_tool(ctx)

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            bad_mat = {
                "shader_model": "Water",
                "roughness": -0.5,
                "ior": 0.0,
                "clearcoat": 2.0,
                "sss_strength": -1.0,
            }
            try:
                res = host.client.call(tool, bad_mat)
                assert float(res.get("roughness", 0.0)) >= 0.0 and float(res.get("ior", 1.0)) > 0.0, res
            except HostRpcError as exc:
                msg = str(exc).lower()
                assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                assert any(k in msg for k in ("roughness", "ior", "invalid", "range")), str(exc)


# ---------------------------------------------------------------------------
# F10: Bruneton Physical Sky, Volumetric Clouds & Weather (5 tests: 4 LIVE, 1 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F10-01",
    tier=2,
    features=["F10"],
    title="native_set_weather rejects unknown weather preset cleanly",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f10_01_weather_unknown_preset_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_set_weather", {"preset": "acid_tornado"})
                raise AssertionError("Unknown weather preset must raise HostRpcError")
            except HostRpcError as exc:
                assert "unknown weather preset" in str(exc).lower(), str(exc)


@e2e_test(
    id="T2-F10-02",
    tier=2,
    features=["F10"],
    title="native_set_weather wraps negative/>24 astronomical hours and clamps latitude to [-89,+89]",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f10_02_weather_hour_wraparound_and_latitude_clamp(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for hour, lat, expected_hour in (
                (-5.0, -95.0, 19.0),
                (24.0, 95.0, 0.0),
                (30.5, 0.0, 6.5),
            ):
                res = host.client.call(
                    "native_set_weather",
                    {"hour": hour, "latitude_deg": lat, "step_dt": 0.1},
                )
                assert 0.0 <= float(res["hour"]) < 24.0, res
                assert abs(float(res["hour"]) - expected_hour) < 1e-4, res
                assert math.isfinite(float(res["solar_elevation_deg"])), res
                assert math.isfinite(float(res["sun_intensity"])) and float(res["sun_intensity"]) >= 0.0, res


@e2e_test(
    id="T2-F10-03",
    tier=2,
    features=["F10"],
    title="native_set_weather bounds cloud_coverage, surface_wetness, and snow_coverage for Blizzard/Clear and dt=0",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f10_03_weather_blizzard_clear_and_zero_dt_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for preset, dt, trans in (
                ("blizzard", 0.0, -1.0),
                ("blizzard", 1.0, 0.0),
                ("clear", 0.0, -5.0),
            ):
                res = host.client.call(
                    "native_set_weather",
                    {"preset": preset, "step_dt": dt, "transition_seconds": trans},
                )
                for key in ("cloud_coverage", "surface_wetness", "snow_coverage"):
                    val = float(res[key])
                    assert math.isfinite(val) and 0.0 <= val <= 1.0, f"{preset} {key}={val}: {res}"
                assert math.isfinite(float(res["wind_speed_mps"])) and float(res["wind_speed_mps"]) >= 0.0, res


@e2e_test(
    id="T2-F10-04",
    tier=2,
    features=["F10"],
    title="Atmosphere negative densities and oversized fog_volume/decal arrays truncate without buffer overflow",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f10_04_atmosphere_and_cinematic_post_overflow_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            atmo = host.client.call(
                "native_set_atmosphere",
                {
                    "fog_density": -10.0,
                    "fog_height_falloff": -5.0,
                    "bloom_intensity": -2.0,
                    "godray_strength": 500.0,
                },
            )
            assert math.isfinite(float(atmo["fog_density"])), atmo

            excess_fog = [{"center": [float(i), 1.0, 0.0], "radius": 2.0, "density": 0.2} for i in range(64)]
            excess_decals = [
                {"center": [float(i), 0.0, 0.0], "radius": 0.5, "normal": [0.0, 1.0, 0.0], "opacity": 0.7}
                for i in range(128)
            ]
            post = host.client.call(
                "native_set_cinematic_post",
                {"local_fog_volumes": excess_fog, "decals": excess_decals},
            )
            assert math.isfinite(float(post["dof_focus_distance"])), post

            rf = host.client.call("native_render_frame", {"frames": 1})
            assert rf["frames"] == 1 and "protocol" in host.client.health()


@e2e_test(
    id="T2-F10-05",
    tier=2,
    features=["F10"],
    title="Bruneton physical sky and volumetric clouds at horizon/nadir/zenith extremes produce finite pixels",
    requires=("has_host", "has_capture_diagnostic"),
    milestone="M2",
)
def test_t2_f10_05_bruneton_sky_nadir_zenith_and_zero_density(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            host.client.call(
                "native_set_atmosphere",
                {"fog_density": 0.0, "bloom_intensity": 0.0, "godray_strength": 0.0},
            )
            for hour in (0.0, 6.0, 12.0, 18.0):
                host.client.call("native_set_weather", {"preset": "clear", "hour": hour, "latitude_deg": 0.0})
                cap = host.client.call("capture_diagnostic", {"mode": "beauty"})
                assert cap.get("ok") is True, cap
                _assert_all_finite(cap)
            assert "protocol" in host.client.health()
