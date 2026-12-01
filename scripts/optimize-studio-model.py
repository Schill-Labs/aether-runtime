"""Prepare the verified Studio model for web distribution with lossless WebP textures."""
import hashlib
from io import BytesIO
import json
from pathlib import Path
import struct
import sys

from PIL import Image


def convert(source: bytes) -> bytes:
    if hashlib.sha256(source).hexdigest() != "a79458c4b02d695187a952f23a63b8bf278e7bc3d316a3c2a314f2d6974181f1":
        raise ValueError("Expected the authored Photoreal Studio Lantern.glb")

    json_end = 20 + struct.unpack_from("<I", source, 12)[0]
    model = json.loads(source[20:json_end])
    binary = memoryview(source)[json_end + 8:]
    views = model["bufferViews"]
    replacements = {}

    for image in model["images"]:
        index = image["bufferView"]
        view = views[index]
        offset = view.get("byteOffset", 0)
        with Image.open(BytesIO(binary[offset:offset + view["byteLength"]])) as png:
            if {"icc_profile", "exif", "gamma", "chromaticity"} & png.info.keys():
                raise ValueError("Texture has color or orientation metadata")
            encoded = BytesIO()
            png.save(encoded, "WEBP", lossless=True, quality=100, method=6, exact=True)
            with Image.open(encoded) as decoded:
                if png.convert("RGBA").tobytes() != decoded.convert("RGBA").tobytes():
                    raise ValueError("Lossless WebP changed the authored texture")
            replacements[index] = encoded.getvalue()
        image["mimeType"] = "image/webp"

    packed = bytearray()
    for index, view in enumerate(views):
        offset = view.get("byteOffset", 0)
        payload = replacements.get(index, binary[offset:offset + view["byteLength"]])
        view["byteOffset"], view["byteLength"] = len(packed), len(payload)
        packed.extend(payload)
        packed.extend(bytes((-len(packed)) % 4))
    model["buffers"][0]["byteLength"] = len(packed)

    extension = "EXT_texture_webp"
    for texture in model["textures"]:
        texture.setdefault("extensions", {})[extension] = {"source": texture.pop("source")}
    model.setdefault("extensionsUsed", []).append(extension)
    model.setdefault("extensionsRequired", []).append(extension)

    metadata = json.dumps(model, separators=(",", ":")).encode("utf8")
    metadata += b" " * ((-len(metadata)) % 4)
    chunks = struct.pack("<I4s", len(metadata), b"JSON") + metadata
    chunks += struct.pack("<I4s", len(packed), b"BIN\0") + packed
    return struct.pack("<4sII", b"glTF", 2, 12 + len(chunks)) + chunks


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: python scripts/optimize-studio-model.py <authored GLB> <web GLB>")
    source, output = map(Path, sys.argv[1:])
    if source.resolve() == output.resolve():
        raise SystemExit("The web GLB must have a different path from the authored GLB")
    original = source.read_bytes()
    converted = convert(original)
    output.write_bytes(converted)
    print(f"{len(original):,} to {len(converted):,} bytes, SHA-256 {hashlib.sha256(converted).hexdigest()}")
