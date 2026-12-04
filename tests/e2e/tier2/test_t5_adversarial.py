"""Tier 5 white-box adversarial regression E2E tests (GAP-01..GAP-08) integrated into Tier 2 pipeline suite."""

from __future__ import annotations

import base64
import hashlib
import json
import os
import socket
import struct
import subprocess
import sys
from pathlib import Path
from typing import Any

from fixtures.generators import (
    build_png_bytes,
    write_aether_meta,
)
from lib.clients import (
    CookProcess,
    HostProcess,
    HostRpcError,
    WebSocketClient,
)
from lib.registry import E2EContext, e2e_test


def _build_ktx2_bytes(w: int, h: int, vk_format: int, payload: bytes) -> bytes:
    buf = bytearray(104 + len(payload))
    buf[0:12] = b"\xABKTX 20\xBB\r\n\x1A\n"
    struct.pack_into("<IIIIIII", buf, 12, vk_format, 1, w, h, 0, 0, 1)
    struct.pack_into("<II", buf, 40, 1, 0)
    struct.pack_into("<QQQ", buf, 80, 104, len(payload), len(payload))
    buf[104:] = payload
    return bytes(buf)


def _rgba_png_bytes(w: int = 4, h: int = 4, rgba: tuple[int, int, int, int] = (160, 160, 160, 255)) -> bytes:
    row = bytes(rgba) * w
    return build_png_bytes(w, h, color_type=6, bit_depth=8, rows=[row] * h)


def _build_ao_only_glb(path: Path) -> Path:
    png_bytes = _rgba_png_bytes(2, 2, (160, 160, 160, 255))
    pos_bytes = struct.pack("<9f", 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
    uv_bytes = struct.pack("<6f", 0.0, 0.0, 1.0, 0.0, 0.0, 1.0)
    bin_buf = bytearray(pos_bytes + uv_bytes)
    img_off = len(bin_buf)
    bin_buf.extend(png_bytes)
    while len(bin_buf) % 4 != 0:
        bin_buf.append(0)
    doc = {
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "materials": [{"occlusionTexture": {"index": 0}}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 2, "mimeType": "image/png"}],
        "buffers": [{"byteLength": len(bin_buf)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pos_bytes)},
            {"buffer": 0, "byteOffset": len(pos_bytes), "byteLength": len(uv_bytes)},
            {"buffer": 0, "byteOffset": img_off, "byteLength": len(png_bytes)},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
        ],
    }
    json_bytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4 != 0:
        json_bytes += b" "
    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_buf)
    glb = bytearray()
    glb.extend(b"glTF")
    glb.extend(struct.pack("<II", 2, total_len))
    glb.extend(struct.pack("<I4s", len(json_bytes), b"JSON"))
    glb.extend(json_bytes)
    glb.extend(struct.pack("<I4s", len(bin_buf), b"BIN\x00"))
    glb.extend(bin_buf)
    path.write_bytes(bytes(glb))
    return path


@e2e_test(
    id="T2_T5_01",
    tier=2,
    features=("P07",),
    title="GAP-01: Crafted KTX2 0x80000000x0x80000000 integer-overflow payload rejected by host and cook",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_01_ktx2_integer_overflow_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_01_") as iso:
        bad_ktx = iso.path("evil_overflow.ktx2")
        bad_ktx.write_bytes(_build_ktx2_bytes(0x8000_0000, 0x8000_0000, 37, b"\x00" * 16))

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(bad_ktx)})
                raise AssertionError(f"Expected HostRpcError for overflow KTX2, got {res}")
            except HostRpcError:
                pass

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)
        res = cook.run(["--input", str(bad_ktx), "--output", str(iso.cook_out), "--strict"])
        assert res.returncode != 0, f"Expected non-zero exit for overflow KTX2: {res.stdout}\n{res.stderr}"


@e2e_test(
    id="T2_T5_02",
    tier=2,
    features=("P15",),
    title="GAP-02: Extreme 1e30 OBJ coordinates rejected promptly by rerecast navmesh build",
    requires=("has_host",),
    milestone="M6",
)
def test_t2_t5_02_rerecast_extreme_coord_fails_fast(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_02_") as iso:
        obj_p = iso.path("extreme.obj")
        obj_p.write_text(
            "v -1e30 0 0\nv 1e30 0 0\nv 0 0 1e30\nf 1 2 3\n",
            encoding="utf-8",
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 15.0)) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(obj_p)})
            assert imp.get("imported", {}).get("triangles") == 1, imp
            try:
                res = host.client.call("rebuild_nav", {"backend": "rerecast"})
                raise AssertionError(f"Expected HostRpcError for 1e30 rerecast build, got {res}")
            except HostRpcError as exc:
                assert "bound" in str(exc).lower() or "exceed" in str(exc).lower(), exc


@e2e_test(
    id="T2_T5_03",
    tier=2,
    features=("P07",),
    title="GAP-03: glTF external URI path traversal (../ and %2e%2e/) denied",
    requires=("has_host",),
    milestone="M6",
)
def test_t2_t5_03_gltf_uri_path_traversal_denied(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_03_") as iso:
        secret = iso.work / "outside_secret.txt"
        secret.write_text("0.0 0.0 0.0 1.0 0.0 0.0 0.0 1.0 0.0", encoding="utf-8")
        sub = iso.work / "sub"
        sub.mkdir(parents=True, exist_ok=True)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for idx, uri in enumerate(("../outside_secret.txt", "%2e%2e/outside_secret.txt")):
                gltf_p = sub / f"trav_{idx}.gltf"
                gltf_p.write_text(
                    json.dumps(
                        {
                            "asset": {"version": "2.0"},
                            "scene": 0,
                            "scenes": [{"nodes": [0]}],
                            "nodes": [{"mesh": 0}],
                            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
                            "buffers": [{"uri": uri, "byteLength": 36}],
                            "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}],
                            "accessors": [
                                {
                                    "bufferView": 0,
                                    "componentType": 5126,
                                    "count": 3,
                                    "type": "VEC3",
                                    "min": [0, 0, 0],
                                    "max": [1, 1, 0],
                                }
                            ],
                        }
                    ),
                    encoding="utf-8",
                )
                try:
                    res = host.client.call("native_import_asset", {"path": str(gltf_p)})
                    raise AssertionError(f"Expected traversal rejection for {uri}, got {res}")
                except HostRpcError:
                    pass


@e2e_test(
    id="T2_T5_04",
    tier=2,
    features=("P11",),
    title="GAP-04: Terrain sculpt rejects 1e308 f64->f32 overflow without corrupting heights",
    requires=("has_host",),
    milestone="M6",
)
def test_t2_t5_04_terrain_sculpt_overflow_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            gen = host.client.call("native_terrain_foliage", {"action": "generate", "width": 9, "depth": 9})
            assert gen.get("ok") is True, gen
            try:
                res = host.client.call(
                    "native_terrain_foliage",
                    {"action": "sculpt", "brush": "raise", "strength": 1.0e308},
                )
                raise AssertionError(f"Expected sculpt overflow error, got {res}")
            except HostRpcError:
                pass
            # Subsequent valid sculpt/query confirms heights remained finite
            after = host.client.call(
                "native_terrain_foliage",
                {"action": "sculpt", "brush": "raise", "strength": 0.0},
            )
            assert after.get("ok") is True and after.get("center_height") is not None, after
            assert all(c is not None for c in after.get("center_normal", [])), after


@e2e_test(
    id="T2_T5_05",
    tier=2,
    features=("P16", "P07"),
    title="GAP-05 & GAP-06: Contradictory provenance, ao_only.glb linear occlusion, and hero_orm_01.png sRGB rejected",
    requires=("has_aether_cook",),
    milestone="M6",
)
def test_t2_t5_05_provenance_occlusion_and_numbered_orm_checks(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_05_") as iso:
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)

        # 1) Contradictory provenance: origin="human" with ai_generated=true
        prov_dir = iso.path("prov_bad")
        prov_dir.mkdir(parents=True, exist_ok=True)
        (prov_dir / "tex.png").write_bytes(_rgba_png_bytes(4, 4))
        write_aether_meta(
            prov_dir / "tex.png.aether.meta",
            kind="texture",
            ai_provenance={"origin": "human", "ai_generated": True, "human_authored_ratio": 0.0},
        )
        r_prov = cook.run(["--input", str(prov_dir), "--output", str(iso.path("out_prov")), "--provenance"])
        assert r_prov.returncode != 0, f"Expected contradictory provenance failure: {r_prov.stdout}\n{r_prov.stderr}"

        # 2) hero_orm_01.png.aether.meta with color_space="srgb" rejected by --validate-orm
        orm_dir = iso.path("orm_bad")
        orm_dir.mkdir(parents=True, exist_ok=True)
        (orm_dir / "hero_orm_01.png").write_bytes(_rgba_png_bytes(4, 4))
        write_aether_meta(
            orm_dir / "hero_orm_01.png.aether.meta",
            kind="texture",
            import_settings={"color_space": "srgb"},
        )
        r_orm = cook.run(["--input", str(orm_dir), "--output", str(iso.path("out_orm")), "--validate-orm"])
        assert r_orm.returncode != 0, f"Expected hero_orm_01 srgb failure: {r_orm.stdout}\n{r_orm.stderr}"

        # 3) ao_only.glb occlusionTexture cooked with srgb == false
        ao_dir = iso.path("ao_in")
        ao_dir.mkdir(parents=True, exist_ok=True)
        _build_ao_only_glb(ao_dir / "ao_only.glb")
        ao_out = iso.path("ao_out")
        r_ao = cook.run(["--input", str(ao_dir), "--output", str(ao_out), "--strict"])
        assert r_ao.returncode == 0, f"ao_only.glb cook failed: {r_ao.stderr}\n{r_ao.stdout}"
        manifest = json.loads((ao_out / "cook_manifest.json").read_text(encoding="utf-8"))
        assert manifest["textures"][0]["srgb"] is False, manifest


@e2e_test(
    id="T2_T5_06",
    tier=2,
    features=("P14",),
    title="GAP-07: WebSocket /ws/viewport rejects 130B PING and fragmented PING with close code 1002",
    requires=("has_host", "has_ws_viewport"),
    milestone="M6",
)
def test_t2_t5_06_ws_viewport_control_frame_rfc6455_1002(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            ws_url = host.client.ws_viewport_url()
            assert ws_url.startswith("ws://")
            host_port = ws_url[len("ws://") :].split("/", 1)[0]
            h_name, h_port_s = host_port.split(":")

            for label, fin, payload in (("130B_ping", True, b"P" * 130), ("frag_ping", False, b"hi")):
                sock = socket.create_connection((h_name, int(h_port_s)), timeout=5.0)
                try:
                    ws_key = base64.b64encode(os.urandom(16)).decode("ascii")
                    sock.sendall(
                        (
                            f"GET /ws/viewport HTTP/1.1\r\n"
                            f"Host: {host_port}\r\n"
                            f"Upgrade: websocket\r\n"
                            f"Connection: Upgrade\r\n"
                            f"Sec-WebSocket-Key: {ws_key}\r\n"
                            f"Sec-WebSocket-Version: 13\r\n\r\n"
                        ).encode("ascii")
                    )
                    buf = bytearray()
                    while b"\r\n\r\n" not in buf:
                        chunk = sock.recv(4096)
                        if not chunk:
                            raise AssertionError(f"{label}: EOF during WS handshake")
                        buf.extend(chunk)
                    head_b, rest = bytes(buf).split(b"\r\n\r\n", 1)
                    assert b"101" in head_b, f"{label}: handshake failed: {head_b!r}"
                    rx = bytearray(rest)

                    # Send masked raw frame
                    b1 = (0x80 if fin else 0x00) | 0x09
                    mask = b"\x11\x22\x33\x44"
                    masked_pl = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
                    if len(payload) < 126:
                        hdr = struct.pack("!BB", b1, 0x80 | len(payload))
                    else:
                        hdr = struct.pack("!BBH", b1, 0x80 | 126, len(payload))
                    sock.sendall(hdr + mask + masked_pl)

                    def _recv_n(n: int) -> bytes:
                        while len(rx) < n:
                            c = sock.recv(4096)
                            if not c:
                                raise EOFError("eof")
                            rx.extend(c)
                        out = bytes(rx[:n])
                        del rx[:n]
                        return out

                    got_1002 = False
                    for _ in range(10):
                        f1, f2 = _recv_n(2)
                        op = f1 & 0x0F
                        ln = f2 & 0x7F
                        if ln == 126:
                            (ln,) = struct.unpack("!H", _recv_n(2))
                        elif ln == 127:
                            (ln,) = struct.unpack("!Q", _recv_n(8))
                        pl = _recv_n(ln) if ln else b""
                        assert op != 0xA, f"{label}: server must never echo invalid control frame as PONG"
                        if op == 0x8:
                            assert len(pl) >= 2, f"{label}: close frame missing code"
                            (code,) = struct.unpack("!H", pl[:2])
                            assert code == 1002, f"{label}: expected close 1002, got {code}"
                            got_1002 = True
                            break
                    assert got_1002, f"{label}: did not receive close frame 1002"
                finally:
                    sock.close()


@e2e_test(
    id="T2_T5_07",
    tier=2,
    features=("P10", "P11"),
    title="GAP-08: vo_facs_worker --ink colliding knots stay distinct and Tiled AAA= base64 remainder fails",
    requires=("has_host", "has_vo_facs_worker"),
    milestone="M6",
)
def test_t2_t5_07_vo_colliding_knots_and_tiled_b64_remainder(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("aether_t5_07_") as iso:
        # 1) vo_facs_worker colliding knot names
        ink_p = iso.path("collide.ink.json")
        ink_p.write_text(
            json.dumps(
                {
                    "inkVersion": 21,
                    "root": [
                        "^Root line.",
                        "\n",
                        "done",
                        {
                            "knot_1": ["^First line.", "\n", "done"],
                            "knot 1": ["^Second colliding line.", "\n", "done"],
                        },
                    ],
                }
            ),
            encoding="utf-8",
        )
        vo_out = iso.path("vo_out")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--ink",
                str(ink_p),
                "--output-dir",
                str(vo_out),
            ],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=max(ctx.timeout, 90.0),
            check=False,
        )
        assert proc.returncode == 0, f"vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        data = json.loads(proc.stdout.strip().splitlines()[-1])
        assert data.get("ok") is True and len(data["knots"]) == 2, data
        wavs = [k["wav"] for k in data["knots"]]
        jsons = [k["json"] for k in data["knots"]]
        assert len(set(wavs)) == 2 and len(set(jsons)) == 2, data
        for p_str in wavs + jsons:
            assert Path(p_str).is_file(), f"Missing output {p_str}"

        # 2) Tiled .tmx and .tmj base64 remainder "AAA=" rejected
        bad_tmx = iso.path("bad_b64.tmx")
        bad_tmx.write_text(
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<map version="1.10" orientation="orthogonal" width="1" height="1" tilewidth="16" tileheight="16">'
            '<layer id="1" name="Ground" width="1" height="1"><data encoding="base64">AAA=</data></layer>'
            "</map>",
            encoding="utf-8",
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(bad_tmx)})
                raise AssertionError(f"Expected error for AAA= base64 .tmx, got {res}")
            except HostRpcError:
                pass


def _build_bmp_54(width: int, height: int, bpp: int = 32) -> bytes:
    buf = bytearray(54)
    buf[0:2] = b"BM"
    struct.pack_into("<I", buf, 10, 54)
    struct.pack_into("<I", buf, 14, 40)
    struct.pack_into("<ii", buf, 18, width, height)
    struct.pack_into("<HH", buf, 26, 1, bpp)
    return bytes(buf)


@e2e_test(
    id="T2_T5_08",
    tier=2,
    features=("P07",),
    title="NEW-GAP-01 & NEW-GAP-02: Crafted 54B BMP (0x7FFFFFFF x i32::MIN, 100000x100000) & 45B HDR (-Y 100000 +X 100000) rejected promptly",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_08_bmp_and_hdr_bounds_rejected_promptly(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_08_") as iso:
        bmp_overflow = iso.path("evil_overflow.bmp")
        bmp_overflow.write_bytes(_build_bmp_54(0x7FFF_FFFF, -0x8000_0000, 32))

        bmp_huge = iso.path("evil_huge.bmp")
        bmp_huge.write_bytes(_build_bmp_54(100_000, 100_000, 32))

        hdr_huge = iso.path("evil_huge.hdr")
        hdr_huge_bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 100000 +X 100000\n"
        hdr_huge.write_bytes(hdr_huge_bytes)

        pack_bmp_overflow = iso.path("pack_bmp_overflow")
        pack_bmp_overflow.mkdir(parents=True, exist_ok=True)
        (pack_bmp_overflow / "albedo.bmp").write_bytes(_build_bmp_54(0x7FFF_FFFF, -0x8000_0000, 32))

        pack_bmp_huge = iso.path("pack_bmp_huge")
        pack_bmp_huge.mkdir(parents=True, exist_ok=True)
        (pack_bmp_huge / "albedo.bmp").write_bytes(_build_bmp_54(100_000, 100_000, 32))

        pack_hdr_huge = iso.path("pack_hdr_huge")
        pack_hdr_huge.mkdir(parents=True, exist_ok=True)
        (pack_hdr_huge / "albedo.hdr").write_bytes(hdr_huge_bytes)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 10.0)) as host:
            assert host.client is not None
            for label, bad_path in (
                ("bmp_overflow", bmp_overflow),
                ("bmp_huge", bmp_huge),
                ("hdr_huge", hdr_huge),
                ("pack_bmp_overflow", pack_bmp_overflow),
                ("pack_bmp_huge", pack_bmp_huge),
                ("pack_hdr_huge", pack_hdr_huge),
            ):
                try:
                    res = host.client.call("native_import_asset", {"path": str(bad_path)})
                    raise AssertionError(f"Expected HostRpcError for {label}, got {res}")
                except HostRpcError:
                    pass

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=min(ctx.timeout, 15.0))
        for idx, (label, bad_path) in enumerate((
            ("bmp_overflow", bmp_overflow),
            ("bmp_huge", bmp_huge),
            ("hdr_huge", hdr_huge),
        )):
            res = cook.run(["--input", str(bad_path), "--output", str(iso.path(f"out_{idx}")), "--strict"])
            assert res.returncode == 1, (
                f"{label}: expected clean rc=1 error (not panic/OOM), got rc={res.returncode}\n"
                f"STDOUT: {res.stdout}\nSTDERR: {res.stderr}"
            )


@e2e_test(
    id="T2_T5_09",
    tier=2,
    features=("P07",),
    title="NEW-GAP-03: Crafted 108B PLY (element vertex 10000000000 / face 10000000000) rejected without OOM abort",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_09_ply_element_bounds_rejected_promptly(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_09_") as iso:
        ply_v = iso.path("evil_vertex.ply")
        ply_v.write_text(
            "ply\nformat ascii 1.0\nelement vertex 10000000000\n"
            "property float x\nproperty float y\nproperty float z\nend_header\n",
            encoding="utf-8",
        )
        ply_f = iso.path("evil_face.ply")
        ply_f.write_text(
            "ply\nformat ascii 1.0\nelement vertex 3\n"
            "property float x\nproperty float y\nproperty float z\n"
            "element face 10000000000\nproperty list uchar int vertex_indices\n"
            "end_header\n0 0 0\n1 0 0\n0 1 0\n",
            encoding="utf-8",
        )

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 10.0)) as host:
            assert host.client is not None
            for label, bad_ply in (("ply_vertex", ply_v), ("ply_face", ply_f)):
                try:
                    res = host.client.call("native_import_asset", {"path": str(bad_ply)})
                    raise AssertionError(f"Expected HostRpcError for {label}, got {res}")
                except HostRpcError:
                    pass

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=min(ctx.timeout, 15.0))
        for idx, (label, bad_ply) in enumerate((("ply_vertex", ply_v), ("ply_face", ply_f))):
            res = cook.run(["--input", str(bad_ply), "--output", str(iso.path(f"out_{idx}")), "--strict"])
            assert res.returncode == 1, (
                f"{label}: expected clean rc=1 error (not OOM), got rc={res.returncode}\n"
                f"STDOUT: {res.stdout}\nSTDERR: {res.stderr}"
            )


def _build_meshopt_glb(count: int, byte_stride: int, enc_len: int = 16, mode: str = "ATTRIBUTES") -> bytes:
    doc = {
        "asset": {"version": "2.0"},
        "extensionsUsed": ["EXT_meshopt_compression"],
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": 36}],
        "bufferViews": [
            {
                "buffer": 0,
                "byteOffset": 0,
                "byteLength": 36,
                "extensions": {
                    "EXT_meshopt_compression": {
                        "buffer": 0,
                        "byteOffset": 0,
                        "byteLength": enc_len,
                        "byteStride": byte_stride,
                        "count": count,
                        "mode": mode,
                    }
                },
            }
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0, 0, 0],
                "max": [0, 0, 0],
            }
        ],
    }
    json_bytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4 != 0:
        json_bytes += b" "
    bin_bytes = b"\x00" * 36
    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_bytes)
    glb = bytearray()
    glb.extend(b"glTF")
    glb.extend(struct.pack("<II", 2, total_len))
    glb.extend(struct.pack("<I4s", len(json_bytes), b"JSON"))
    glb.extend(json_bytes)
    glb.extend(struct.pack("<I4s", len(bin_bytes), b"BIN\x00"))
    glb.extend(bin_bytes)
    return bytes(glb)


@e2e_test(
    id="T2_T5_10",
    tier=2,
    features=("P07",),
    title="NEW-GAP-04: ~500B GLB with EXT_meshopt_compression count=10000000000 byteStride=12 rejected without OOM abort",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_10_ext_meshopt_oom_rejected_promptly(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_10_") as iso:
        evil_glb = iso.path("evil_meshopt.glb")
        glb_bytes = _build_meshopt_glb(10_000_000_000, 12, enc_len=16, mode="ATTRIBUTES")
        assert len(glb_bytes) < 700, len(glb_bytes)
        evil_glb.write_bytes(glb_bytes)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 10.0)) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(evil_glb)})
                raise AssertionError(f"Expected HostRpcError for evil EXT_meshopt_compression GLB, got {res}")
            except HostRpcError as exc:
                assert "EXT_meshopt_compression" in str(exc), exc

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=min(ctx.timeout, 15.0))
        res = cook.run(["--input", str(evil_glb), "--output", str(iso.cook_out), "--strict"])
        assert res.returncode == 1, (
            f"Expected clean rc=1 error (not OOM abort), got rc={res.returncode}\n"
            f"STDOUT: {res.stdout}\nSTDERR: {res.stderr}"
        )
        assert "EXT_meshopt_compression" in (res.stdout + res.stderr), (res.stdout, res.stderr)


def _build_37b_evil_jpeg(width: int, height: int, hv: int) -> bytes:
    jpg = bytearray()
    jpg.extend(b"\xFF\xD8")
    jpg.extend(
        struct.pack(
            ">HHBHHB",
            0xFFC0,
            17,
            8,
            height,
            width,
            3,
        )
    )
    jpg.extend(bytes([1, hv, 0, 2, hv, 0, 3, hv, 0]))
    jpg.extend(bytes([0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00]))
    jpg.extend(b"\xFF\xD9")
    assert len(jpg) == 37, len(jpg)
    return bytes(jpg)


@e2e_test(
    id="T2_T5_11",
    tier=2,
    features=("P07",),
    title="NEW-GAP-05: 37B 16384x16384 JPEG (h_samp=15/v_samp=15 and 3 GiB plane bypass) rejected promptly without multi-GB spike",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_11_jpeg_sampling_and_plane_cap_rejected_promptly(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_11_") as iso:
        evil_samp15 = iso.path("evil_samp15.jpg")
        evil_samp15.write_bytes(_build_37b_evil_jpeg(16384, 16384, 0xFF))

        evil_3gb = iso.path("evil_3gb_planes.jpg")
        evil_3gb.write_bytes(_build_37b_evil_jpeg(16384, 16384, 0x11))

        pack_samp15 = iso.path("pack_jpg_samp15")
        pack_samp15.mkdir(parents=True, exist_ok=True)
        (pack_samp15 / "albedo.jpg").write_bytes(evil_samp15.read_bytes())

        pack_3gb = iso.path("pack_jpg_3gb")
        pack_3gb.mkdir(parents=True, exist_ok=True)
        (pack_3gb / "albedo.jpg").write_bytes(evil_3gb.read_bytes())

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 10.0)) as host:
            assert host.client is not None
            for label, pack_dir in (("pack_samp15", pack_samp15), ("pack_3gb", pack_3gb)):
                try:
                    res = host.client.call("native_import_asset", {"path": str(pack_dir)})
                    raise AssertionError(f"Expected HostRpcError for {label}, got {res}")
                except HostRpcError:
                    pass

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=min(ctx.timeout, 15.0))
        for idx, (label, bad_jpg) in enumerate((("samp15", evil_samp15), ("3gb_planes", evil_3gb))):
            res = cook.run(["--input", str(bad_jpg), "--output", str(iso.path(f"out_jpg_{idx}")), "--strict"])
            assert res.returncode == 1, (
                f"{label}: expected clean rc=1 error, got rc={res.returncode}\n"
                f"STDOUT: {res.stdout}\nSTDERR: {res.stderr}"
            )


def _build_crafted_dc_cat_jpeg(dc_counts: list[int], dc_cat: int) -> bytes:
    assert len(dc_counts) == 16
    jpg = bytearray()
    jpg.extend(b"\xFF\xD8")
    jpg.extend(b"\xFF\xDB\x00\x43\x00")
    jpg.extend(bytes([16] * 64))
    jpg.extend(b"\xFF\xC0\x00\x0B\x08\x00\x08\x00\x08\x01\x01\x11\x00")
    jpg.extend(b"\xFF\xC4\x00\x14\x00")
    jpg.extend(bytes(dc_counts))
    jpg.append(dc_cat & 0xFF)
    jpg.extend(b"\xFF\xC4\x00\x14\x10")
    jpg.extend(bytes([1] + [0] * 15))
    jpg.append(0x00)
    jpg.extend(b"\xFF\xDA\x00\x08\x01\x01\x00\x00\x3F\x00")
    jpg.extend(b"\x00\x00")
    jpg.extend(b"\xFF\xD9")
    assert len(jpg) == 142, len(jpg)
    return bytes(jpg)


@e2e_test(
    id="T2_T5_12",
    tier=2,
    features=("P07",),
    title="NEW-GAP-06: 142B crafted JPEGs with dc_cat=255/249/32 rejected promptly by cook and host without hang",
    requires=("has_host", "has_aether_cook"),
    milestone="M6",
)
def test_t2_t5_12_jpeg_crafted_dc_category_no_hang(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t5_12_") as iso:
        cases = (
            ("dc_cat_255", _build_crafted_dc_cat_jpeg([0, 1] + [0] * 14, 255)),
            ("dc_cat_249", _build_crafted_dc_cat_jpeg([0] * 7 + [1] + [0] * 8, 249)),
            ("dc_cat_32", _build_crafted_dc_cat_jpeg([1] + [0] * 15, 32)),
        )
        jpg_paths: list[tuple[str, Path]] = []
        pack_dirs: list[tuple[str, Path]] = []
        for label, payload in cases:
            jpg_p = iso.path(f"{label}.jpg")
            jpg_p.write_bytes(payload)
            jpg_paths.append((label, jpg_p))

            pack_dir = iso.path(f"pack_{label}")
            pack_dir.mkdir(parents=True, exist_ok=True)
            (pack_dir / "albedo.jpg").write_bytes(payload)
            pack_dirs.append((label, pack_dir))

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=min(ctx.timeout, 10.0))
        for idx, (label, jpg_p) in enumerate(jpg_paths):
            res = cook.run(["--input", str(jpg_p), "--output", str(iso.path(f"out_{idx}")), "--strict"])
            assert res.returncode == 1, (
                f"{label}: expected rc=1 rejection, got rc={res.returncode}\n"
                f"STDOUT: {res.stdout}\nSTDERR: {res.stderr}"
            )
            assert "dc category" in (res.stdout + res.stderr).lower(), (label, res.stdout, res.stderr)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=min(ctx.timeout, 5.0)) as host:
            assert host.client is not None
            for label, pack_dir in pack_dirs:
                try:
                    res = host.client.call("native_import_asset", {"path": str(pack_dir)})
                    raise AssertionError(f"{label}: expected HostRpcError, got {res}")
                except HostRpcError as exc:
                    assert "dc category" in str(exc).lower(), (label, exc)
