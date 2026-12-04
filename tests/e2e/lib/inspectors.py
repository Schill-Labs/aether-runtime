"""Binary, archive, license token, PE import, and release-leak inspectors."""

from __future__ import annotations

import base64
import binascii
import hashlib
import hmac
import json
import math
import re
import struct
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterable, Sequence

APAK_MAGIC = b"APAK"
AENC_MAGIC = b"AENC"

FORBIDDEN_RELEASE_EXTENSIONS: frozenset[str] = frozenset(
    {
        ".rs",
        ".wgsl",
        ".ts",
        ".tsx",
        ".mts",
        ".cts",
        ".js",
        ".mjs",
        ".cjs",
        ".map",
        ".pdb",
        ".d",
        ".rlib",
        ".toml",
        ".lock",
        ".md",
        ".sh",
        ".ps1",
    }
)

FORBIDDEN_RELEASE_NAME_PATTERNS: tuple[re.Pattern[str], ...] = tuple(
    re.compile(pat, re.IGNORECASE)
    for pat in (
        r"^\.git",
        r"^bench",
        r"^eval",
        r"^scorecard",
        r"^target$",
        r"^crates$",
        r"^src$",
        r"^node_modules$",
        r"^saas$",
    )
)

DEFAULT_RELEASE_ALLOWLIST: frozenset[str] = frozenset(
    {
        "aether-host.exe",
        "Launch_AetherStudio.bat",
        "COMMERCIAL_EULA.txt",
        "README_INSTALL.txt",
        "RELEASE_MANIFEST.json",
    }
)

SUITE_RELEASE_ALLOWLIST: frozenset[str] = DEFAULT_RELEASE_ALLOWLIST | frozenset(
    {
        "aether-studio.exe",
        "aether-player.exe",
        "aether-updater.ps1",
        "update-manifest.json",
    }
)


def fnv1a_64(data: bytes) -> int:
    """Compute FNV-1a 64-bit hash matching ``crates/aether-render/src/asset_cook.rs``."""
    h = 0xCBF29CE484222325
    for b in data:
        h ^= b
        h = (h * 0x00000100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


@dataclass(frozen=True)
class ApakHeader:
    magic: bytes
    version: int
    entry_count: int
    table_offset: int
    encrypted: bool = False


@dataclass(frozen=True)
class ApakEntry:
    name: str
    offset: int
    size: int
    checksum: int


@dataclass
class ApakBundle:
    path: Path
    header: ApakHeader
    entries: list[ApakEntry]
    raw_bytes: bytes

    def get_entry(self, name: str) -> ApakEntry:
        for entry in self.entries:
            if entry.name == name:
                return entry
        raise KeyError(f"Entry '{name}' not found in {self.path}")

    def read_bytes(self, name: str) -> bytes:
        entry = self.get_entry(name)
        return self.raw_bytes[entry.offset : entry.offset + entry.size]


def is_encrypted_apak(path: Path) -> bool:
    """Detect whether an ``.apak`` file uses an encrypted header format."""
    data = Path(path).read_bytes()
    if len(data) < 16:
        raise ValueError(f"APAK file too small ({len(data)} bytes): {path}")
    magic, version, _, _ = struct.unpack_from("<4sIII", data, 0)
    if magic == AENC_MAGIC:
        return True
    if magic != APAK_MAGIC:
        raise ValueError(f"Invalid APAK magic {magic!r} in {path}")
    # v1 plaintext is version == 1; version >= 2 or high flag bits indicate encrypted v2+ container
    return version != 1


def parse_apak_v1(path: Path) -> ApakBundle:
    """Parse an unencrypted ``.apak`` v1 archive and its TOC."""
    p = Path(path)
    data = p.read_bytes()
    if len(data) < 16:
        raise ValueError(f"APAK v1 file too short ({len(data)} bytes): {p}")
    magic, version, entry_count, table_offset = struct.unpack_from("<4sIII", data, 0)
    if magic != APAK_MAGIC:
        raise ValueError(f"Invalid APAK magic {magic!r}, expected b'APAK'")
    if version != 1:
        raise ValueError(f"Unsupported APAK version {version}, expected 1")
    if table_offset < 16 or table_offset > len(data):
        raise ValueError(f"Invalid APAK table_offset {table_offset} for file size {len(data)}")

    header = ApakHeader(
        magic=magic,
        version=version,
        entry_count=entry_count,
        table_offset=table_offset,
        encrypted=False,
    )
    entries: list[ApakEntry] = []
    cursor = table_offset
    for idx in range(entry_count):
        if cursor + 4 > len(data):
            raise ValueError(f"Truncated TOC name_len at entry {idx}")
        (name_len,) = struct.unpack_from("<I", data, cursor)
        cursor += 4
        if cursor + name_len + 24 > len(data):
            raise ValueError(f"Truncated TOC entry {idx}")
        name = data[cursor : cursor + name_len].decode("utf-8")
        cursor += name_len
        offset, size, checksum = struct.unpack_from("<QQQ", data, cursor)
        cursor += 24
        if offset < 16 or offset + size > table_offset:
            raise ValueError(
                f"Entry '{name}' bounds [{offset}..{offset + size}] exceed payload [16..{table_offset}]"
            )
        entries.append(ApakEntry(name=name, offset=offset, size=size, checksum=checksum))

    return ApakBundle(path=p, header=header, entries=entries, raw_bytes=data)


def verify_apak_v1_checksums(path: Path) -> tuple[bool, list[str]]:
    """Verify FNV-1a 64-bit checksums of every entry in an ``.apak`` v1 archive."""
    errors: list[str] = []
    try:
        bundle = parse_apak_v1(path)
    except Exception as exc:
        return False, [str(exc)]

    for entry in bundle.entries:
        payload = bundle.raw_bytes[entry.offset : entry.offset + entry.size]
        actual = fnv1a_64(payload)
        if actual != entry.checksum:
            errors.append(
                f"Checksum mismatch for '{entry.name}': expected {entry.checksum:#018x}, got {actual:#018x}"
            )
    return len(errors) == 0, errors


_B64URL_SEGMENT_RE = re.compile(r"\A[A-Za-z0-9_-]+=*\Z")


def _b64url_decode(segment: str) -> bytes:
    if not segment or not _B64URL_SEGMENT_RE.fullmatch(segment):
        raise ValueError("Invalid base64url segment characters")
    if "=" in segment and len(segment) % 4 != 0:
        raise ValueError("Invalid base64url padding length")
    pad_len = (4 - (len(segment) % 4)) % 4
    padded = segment + ("=" * pad_len)
    try:
        # base64.urlsafe_b64decode has no validate parameter in Python 3.12; use b64decode with altchars=b"-_"
        return base64.b64decode(padded, altchars=b"-_", validate=True)
    except (binascii.Error, ValueError) as exc:
        raise ValueError(f"Invalid base64url segment: {exc}") from exc


@dataclass(frozen=True)
class ParsedLicenseToken:
    version: int
    prefix: str
    payload_b64: str
    signature_raw: str
    signature_bytes: bytes
    payload: dict[str, Any]
    raw_token: str


def parse_license_token(token: str) -> ParsedLicenseToken:
    """Parse and structurally validate ``aeth_lic_v1`` (HMAC hex) or ``aeth_lic_v2`` (Ed25519 b64url) tokens."""
    trimmed = token.strip()
    parts = trimmed.split(".")
    if len(parts) != 3:
        raise ValueError(f"Malformed license token: expected 3 segments, got {len(parts)}")
    prefix, payload_b64, sig_seg = parts
    if not payload_b64 or not sig_seg:
        raise ValueError("Malformed license token: empty payload or signature segment")

    payload_bytes = _b64url_decode(payload_b64)
    payload_obj = json.loads(payload_bytes.decode("utf-8"))
    if not isinstance(payload_obj, dict):
        raise ValueError("License token payload is not a JSON object")

    if prefix == "aeth_lic_v1":
        if len(sig_seg) != 64:
            raise ValueError(f"Expected 64 hex chars for v1 HMAC signature, got {len(sig_seg)}")
        sig_bytes = bytes.fromhex(sig_seg)
        return ParsedLicenseToken(
            version=1,
            prefix=prefix,
            payload_b64=payload_b64,
            signature_raw=sig_seg,
            signature_bytes=sig_bytes,
            payload=payload_obj,
            raw_token=trimmed,
        )

    if prefix == "aeth_lic_v2":
        sig_bytes = _b64url_decode(sig_seg)
        if len(sig_bytes) != 64:
            raise ValueError(f"Expected 64-byte Ed25519 signature for v2 token, got {len(sig_bytes)} bytes")
        tok_ver = payload_obj.get("version")
        if tok_ver is not None and tok_ver != 2:
            raise ValueError(f"v2 token payload has mismatched version {tok_ver!r}")
        return ParsedLicenseToken(
            version=2,
            prefix=prefix,
            payload_b64=payload_b64,
            signature_raw=sig_seg,
            signature_bytes=sig_bytes,
            payload=payload_obj,
            raw_token=trimmed,
        )

    raise ValueError(f"Unsupported license token prefix '{prefix}'")


def verify_v1_hmac(token: str, secret: str) -> bool:
    """Verify an ``aeth_lic_v1`` token's HMAC-SHA256 signature against ``secret``."""
    parsed = parse_license_token(token)
    if parsed.version != 1:
        raise ValueError(f"verify_v1_hmac only verifies v1 tokens, got v{parsed.version}")
    expected = hmac.new(
        secret.encode("utf-8"),
        parsed.payload_b64.encode("ascii"),
        hashlib.sha256,
    ).digest()
    return hmac.compare_digest(expected, parsed.signature_bytes)


@dataclass(frozen=True)
class BinaryMatch:
    pattern: str
    offset: int
    encoding: str


def scan_binary_for_secret(
    exe_path: Path,
    patterns: Sequence[bytes | str | re.Pattern[bytes]],
    *,
    chunk_size: int = 4 * 1024 * 1024,
) -> list[BinaryMatch]:
    """Scan a binary file in chunks for forbidden byte sequences, UTF-8/UTF-16LE strings, or regexes."""
    compiled: list[tuple[str, str, bytes | re.Pattern[bytes]]] = []
    max_pat_len = 64
    for pat in patterns:
        if isinstance(pat, bytes):
            compiled.append((repr(pat), "bytes", pat))
            max_pat_len = max(max_pat_len, len(pat))
        elif isinstance(pat, str):
            u8 = pat.encode("utf-8")
            u16 = pat.encode("utf-16le")
            compiled.append((pat, "utf-8", u8))
            compiled.append((pat, "utf-16le", u16))
            max_pat_len = max(max_pat_len, len(u8), len(u16))
        elif isinstance(pat, re.Pattern):
            compiled.append((pat.pattern, "regex", pat))
            max_pat_len = max(max_pat_len, 64 * 1024)
        else:
            raise TypeError(f"Unsupported scan pattern type: {type(pat)!r}")

    overlap = max_pat_len
    matches: list[BinaryMatch] = []
    seen: set[tuple[str, str, int]] = set()

    p = Path(exe_path)
    with p.open("rb") as fh:
        base_offset = 0
        tail = b""
        while True:
            chunk = fh.read(chunk_size)
            if not chunk:
                break
            buf = tail + chunk
            buf_start = base_offset - len(tail)
            for label, enc, needle in compiled:
                if isinstance(needle, bytes):
                    pos = 0
                    while True:
                        idx = buf.find(needle, pos)
                        if idx < 0:
                            break
                        abs_off = buf_start + idx
                        key = (label, enc, abs_off)
                        if key not in seen:
                            seen.add(key)
                            matches.append(BinaryMatch(pattern=label, offset=abs_off, encoding=enc))
                        pos = idx + 1
                else:
                    for m in needle.finditer(buf):
                        abs_off = buf_start + m.start()
                        key = (label, enc, abs_off)
                        if key not in seen:
                            seen.add(key)
                            matches.append(BinaryMatch(pattern=label, offset=abs_off, encoding=enc))
            base_offset += len(chunk)
            tail = buf[-overlap:] if len(buf) > overlap else buf

    return matches


@dataclass(frozen=True)
class PeImportInfo:
    machine: int
    is_pe32_plus: bool
    dll_imports: dict[str, list[str]]
    raw_dll_names: list[str]

    @property
    def dlls(self) -> set[str]:
        return set(self.dll_imports.keys())


def inspect_pe_imports(exe_path: Path) -> PeImportInfo:
    """Parse Windows PE32 / PE32+ import descriptors without external tools."""
    data = Path(exe_path).read_bytes()
    if len(data) < 64 or data[:2] != b"MZ":
        raise ValueError(f"Not a valid MZ/PE executable: {exe_path}")
    (e_lfanew,) = struct.unpack_from("<I", data, 0x3C)
    if e_lfanew + 24 > len(data) or data[e_lfanew : e_lfanew + 4] != b"PE\x00\x00":
        raise ValueError(f"Missing PE signature in {exe_path}")

    coff_off = e_lfanew + 4
    machine, num_sections, _, _, _, opt_size, _ = struct.unpack_from("<HHIIIHH", data, coff_off)
    opt_off = coff_off + 20
    if opt_off + opt_size > len(data):
        raise ValueError(f"Truncated PE optional header in {exe_path}")

    (magic,) = struct.unpack_from("<H", data, opt_off)
    if magic == 0x20B:
        is_pe32_plus = True
        rva_count_off = opt_off + 108
        dd_off = opt_off + 112
        thunk_fmt = "<Q"
        thunk_size = 8
        ordinal_flag = 1 << 63
    elif magic == 0x10B:
        is_pe32_plus = False
        rva_count_off = opt_off + 92
        dd_off = opt_off + 96
        thunk_fmt = "<I"
        thunk_size = 4
        ordinal_flag = 1 << 31
    else:
        raise ValueError(f"Unsupported PE optional magic {magic:#x} in {exe_path}")

    (num_rva,) = struct.unpack_from("<I", data, rva_count_off)
    if num_rva < 2:
        return PeImportInfo(machine=machine, is_pe32_plus=is_pe32_plus, dll_imports={}, raw_dll_names=[])

    imp_rva, imp_size = struct.unpack_from("<II", data, dd_off + 8)
    sections_off = opt_off + opt_size
    sections: list[tuple[int, int, int, int]] = []
    for i in range(num_sections):
        sec_off = sections_off + i * 40
        vsize, va, rsize, ptr_raw = struct.unpack_from("<IIII", data, sec_off + 8)
        sections.append((va, vsize, rsize, ptr_raw))

    def rva_to_off(rva: int) -> int | None:
        if rva == 0:
            return None
        for va, vsize, rsize, ptr_raw in sections:
            span = max(vsize, rsize)
            if va <= rva < va + span:
                rel = rva - va
                if rel < rsize:
                    return ptr_raw + rel
        return None

    def read_cstr(file_off: int | None) -> str:
        if file_off is None or file_off < 0 or file_off >= len(data):
            return ""
        end = data.find(b"\x00", file_off)
        if end < 0:
            end = len(data)
        return data[file_off:end].decode("ascii", errors="replace")

    if imp_rva == 0 or imp_size == 0:
        return PeImportInfo(machine=machine, is_pe32_plus=is_pe32_plus, dll_imports={}, raw_dll_names=[])

    imp_off = rva_to_off(imp_rva)
    if imp_off is None:
        raise ValueError(f"Could not map import directory RVA {imp_rva:#x} in {exe_path}")

    dll_imports: dict[str, list[str]] = {}
    raw_dll_names: list[str] = []
    desc_idx = 0
    while True:
        cur = imp_off + desc_idx * 20
        if cur + 20 > len(data):
            break
        orig_first_thunk, time_stamp, fwd_chain, name_rva, first_thunk = struct.unpack_from("<IIIII", data, cur)
        if orig_first_thunk == 0 and time_stamp == 0 and fwd_chain == 0 and name_rva == 0 and first_thunk == 0:
            break
        desc_idx += 1

        dll_name = read_cstr(rva_to_off(name_rva))
        if not dll_name:
            continue
        raw_dll_names.append(dll_name)
        norm_dll = dll_name.lower()
        syms = dll_imports.setdefault(norm_dll, [])

        thunk_rva = orig_first_thunk if orig_first_thunk != 0 else first_thunk
        thunk_off = rva_to_off(thunk_rva)
        if thunk_off is None:
            continue
        while thunk_off + thunk_size <= len(data):
            (val,) = struct.unpack_from(thunk_fmt, data, thunk_off)
            thunk_off += thunk_size
            if val == 0:
                break
            if val & ordinal_flag:
                syms.append(f"ORD:{val & 0xFFFF}")
            else:
                hint_name_off = rva_to_off(val & 0x7FFFFFFF)
                if hint_name_off is not None and hint_name_off + 2 < len(data):
                    sym = read_cstr(hint_name_off + 2)
                    if sym:
                        syms.append(sym)

    return PeImportInfo(
        machine=machine,
        is_pe32_plus=is_pe32_plus,
        dll_imports=dll_imports,
        raw_dll_names=raw_dll_names,
    )


def audit_release_dir_no_leaks(
    dir_path: Path,
    *,
    allowlist: Iterable[str] = DEFAULT_RELEASE_ALLOWLIST,
    verify_manifest: bool = True,
) -> tuple[bool, list[str]]:
    """Audit a packaged release directory against ``package-proprietary-release.ps1`` leak rules."""
    root = Path(dir_path)
    if not root.is_dir():
        return False, [f"Release directory does not exist: {root}"]

    allowed = set(allowlist)
    allowed_lower = {name.lower(): name for name in allowed}
    findings: list[str] = []
    present_files: dict[str, Path] = {}

    for entry in sorted(root.iterdir(), key=lambda p: p.name.lower()):
        name = entry.name
        if entry.is_dir():
            findings.append(f"Forbidden subdirectory in release dir: {name}/")
            for pat in FORBIDDEN_RELEASE_NAME_PATTERNS:
                if pat.match(name):
                    findings.append(f"Forbidden directory name '{name}' matches {pat.pattern}")
            continue

        present_files[name.lower()] = entry
        ext = entry.suffix.lower()
        is_allowlisted_updater = (
            name.lower() == "aether-updater.ps1" and "aether-updater.ps1" in allowed_lower
        )
        if ext in FORBIDDEN_RELEASE_EXTENSIONS and not is_allowlisted_updater:
            findings.append(f"Forbidden source/build extension '{ext}' on file '{name}'")
        for pat in FORBIDDEN_RELEASE_NAME_PATTERNS:
            if pat.match(name):
                findings.append(f"Forbidden file name '{name}' matches {pat.pattern}")
        if name.lower() not in allowed_lower:
            findings.append(f"Unlisted file in release dir: '{name}'")

    for req_name in sorted(allowed):
        if req_name.lower() not in present_files:
            findings.append(f"Missing required release file: '{req_name}'")

    if verify_manifest and "release_manifest.json" in present_files:
        manifest_path = present_files["release_manifest.json"]
        try:
            manifest = json.loads(manifest_path.read_text(encoding="utf-8-sig"))
        except Exception as exc:
            findings.append(f"Invalid RELEASE_MANIFEST.json: {exc}")
        else:
            if not isinstance(manifest, dict):
                findings.append("RELEASE_MANIFEST.json root must be an object")
            else:
                for key in ("product", "version", "built_at_utc", "files"):
                    if key not in manifest:
                        findings.append(f"RELEASE_MANIFEST.json missing '{key}'")
                raw_files = manifest.get("files")
                if "files" in manifest and not isinstance(raw_files, list):
                    findings.append("RELEASE_MANIFEST.json 'files' must be a list")
                files_list = raw_files if isinstance(raw_files, list) else []

                resolved_root = root.resolve()
                payload_allowlist_lower = {
                    name.lower(): name for name in allowed if name.lower() != "release_manifest.json"
                }
                seen_manifest_files: set[str] = set()

                for item in files_list:
                    if not isinstance(item, dict):
                        findings.append(f"Manifest entry must be an object, got {type(item).__name__}")
                        continue
                    raw_fname = item.get("file")
                    if not isinstance(raw_fname, str) or not raw_fname or raw_fname.strip() != raw_fname:
                        findings.append(f"Invalid manifest 'file' entry: {raw_fname!r}")
                        continue
                    if (
                        "/" in raw_fname
                        or "\\" in raw_fname
                        or ".." in raw_fname
                        or Path(raw_fname).is_absolute()
                        or bool(Path(raw_fname).drive)
                    ):
                        findings.append(
                            f"Manifest entry contains forbidden path traversal or separator: '{raw_fname}'"
                        )
                        continue

                    fpath = root / raw_fname
                    try:
                        resolved_fpath = fpath.resolve()
                    except OSError as exc:
                        findings.append(f"Manifest entry could not be resolved '{raw_fname}': {exc}")
                        continue
                    if not resolved_fpath.is_relative_to(resolved_root) or resolved_fpath == resolved_root:
                        findings.append(f"Manifest entry resolves outside release directory: '{raw_fname}'")
                        continue

                    fname_lower = raw_fname.lower()
                    if fname_lower in seen_manifest_files:
                        findings.append(f"Duplicate manifest entry: '{raw_fname}'")
                        continue
                    seen_manifest_files.add(fname_lower)

                    if fname_lower not in payload_allowlist_lower:
                        findings.append(f"Manifest entry not in release payload allowlist: '{raw_fname}'")
                        continue

                    if not fpath.is_file():
                        findings.append(f"Manifest entry missing on disk: '{raw_fname}'")
                        continue
                    data = fpath.read_bytes()
                    if item.get("bytes") != len(data):
                        findings.append(
                            f"Manifest byte size mismatch for '{raw_fname}': expected {item.get('bytes')}, got {len(data)}"
                        )
                    actual_sha = hashlib.sha256(data).hexdigest()
                    if str(item.get("sha256", "")).lower() != actual_sha:
                        findings.append(
                            f"Manifest sha256 mismatch for '{raw_fname}': expected {item.get('sha256')}, got {actual_sha}"
                        )

                for req_lower, req_name in sorted(payload_allowlist_lower.items()):
                    if req_lower not in seen_manifest_files:
                        findings.append(f"Manifest missing allowlisted payload file: '{req_name}'")

    return len(findings) == 0, findings


# ---------------------------------------------------------------------------
# Phase 0-3 (P01..P17) artifact & schema inspectors
# ---------------------------------------------------------------------------

_UUID_HYPHEN_RE = re.compile(r"\A[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\Z")
_UUID_HEX32_RE = re.compile(r"\A[0-9a-fA-F]{32}\Z")
_HEX_STR_RE = re.compile(r"\A(?:0x)?[0-9a-fA-F]+\Z")


def is_valid_uuid128(value: str, *, require_v4: bool = False) -> bool:
    """Validate a 128-bit UUID (hyphenated RFC 4122 or 32-char hex)."""
    if not isinstance(value, str):
        return False
    s = value.strip()
    if not (_UUID_HYPHEN_RE.fullmatch(s) or _UUID_HEX32_RE.fullmatch(s)):
        return False
    try:
        parsed = uuid.UUID(s)
    except ValueError:
        return False
    if parsed.int == 0:
        return False
    if require_v4 and parsed.version != 4:
        return False
    return True


def _load_json_input(path_or_obj: Path | str | dict[str, Any], label: str) -> dict[str, Any]:
    if isinstance(path_or_obj, dict):
        return path_or_obj
    p = Path(path_or_obj)
    obj = json.loads(p.read_text(encoding="utf-8-sig"))
    if not isinstance(obj, dict):
        raise ValueError(f"{label} root must be a JSON object, got {type(obj).__name__}")
    return obj


def parse_aether_meta(path: Path) -> dict[str, Any]:
    """Load and structurally parse an ``.aether.meta`` JSON sidecar."""
    return _load_json_input(path, ".aether.meta")


def validate_aether_meta(
    path_or_obj: Path | str | dict[str, Any],
    *,
    require_uuid_v4: bool = False,
    require_ai_provenance: bool = False,
) -> tuple[bool, list[str]]:
    """Validate an ``.aether.meta`` sidecar JSON schema and 128-bit UUID."""
    errors: list[str] = []
    try:
        meta = _load_json_input(path_or_obj, ".aether.meta")
    except Exception as exc:
        return False, [f"Failed to parse .aether.meta: {exc}"]

    if "asset_id" in meta:
        raw_id = meta["asset_id"]
        id_key_label = "asset_id"
    elif "uuid" in meta:
        raw_id = meta["uuid"]
        id_key_label = "uuid"
    elif "id" in meta:
        raw_id = meta["id"]
        id_key_label = "id"
    else:
        raw_id = None
        id_key_label = "asset_id/uuid/id"

    if not isinstance(raw_id, str) or not is_valid_uuid128(raw_id, require_v4=require_uuid_v4):
        kind_req = "UUID v4" if require_uuid_v4 else "128-bit UUID"
        errors.append(f"Invalid or missing {kind_req} in {id_key_label}: {raw_id!r}")

    kind = meta.get("kind") if "kind" in meta else meta.get("asset_kind")
    if not isinstance(kind, str) or not kind.strip():
        errors.append(f"Missing or invalid kind/asset_kind: {kind!r}")

    src_hash = meta.get("source_hash")
    if not isinstance(src_hash, str) or len(src_hash.strip()) < 8 or not _HEX_STR_RE.fullmatch(src_hash.strip()):
        errors.append(f"Missing or non-hex source_hash: {src_hash!r}")

    if "import_settings" in meta and not isinstance(meta["import_settings"], dict):
        errors.append(f"import_settings must be an object, got {type(meta['import_settings']).__name__}")

    prov = meta.get("ai_provenance")
    if require_ai_provenance and prov is None:
        errors.append("Missing required ai_provenance object")
    elif prov is not None:
        if not isinstance(prov, dict):
            errors.append(f"ai_provenance must be an object, got {type(prov).__name__}")
        elif require_ai_provenance and not prov:
            errors.append("ai_provenance object must not be empty when require_ai_provenance=True")
        else:
            origin = prov.get("origin")
            if origin is not None and (not isinstance(origin, str) or not origin.strip()):
                errors.append(f"ai_provenance.origin must be a non-empty string, got {origin!r}")
            ratio = prov.get("human_authored_ratio")
            if ratio is not None:
                if (
                    isinstance(ratio, bool)
                    or not isinstance(ratio, (int, float))
                    or not math.isfinite(float(ratio))
                    or not (0.0 <= float(ratio) <= 1.0)
                ):
                    errors.append(f"ai_provenance.human_authored_ratio out of [0, 1]: {ratio!r}")

    return len(errors) == 0, errors


_STEAM_AI_DISCLOSURE_FLAG_KEYS = (
    "uses_generative_ai",
    "contains_ai_generated",
    "disclosure_required",
    "ai_content_disclosed",
    "disclosed",
    "required",
)


def validate_provenance_manifest(
    path_or_obj: Path | str | dict[str, Any],
    *,
    allow_empty: bool = False,
) -> tuple[bool, list[str]]:
    """Validate a build-time Steam/USCO ``provenance_manifest.json`` artifact."""
    errors: list[str] = []
    try:
        manifest = _load_json_input(path_or_obj, "provenance_manifest.json")
    except Exception as exc:
        return False, [f"Failed to parse provenance_manifest.json: {exc}"]

    entries = None
    for key in ("assets", "entries", "items"):
        if key in manifest:
            entries = manifest[key]
            break
    if not isinstance(entries, list):
        errors.append("provenance_manifest.json missing assets/entries/items list")
        entries = []
    elif not allow_empty and len(entries) == 0:
        errors.append("provenance_manifest.json assets/entries/items list must not be empty")

    steam = None
    for key in ("steam_disclosure", "steam", "ai_generated_disclosure"):
        if key in manifest:
            steam = manifest[key]
            break
    if not isinstance(steam, dict):
        errors.append("provenance_manifest.json missing steam_disclosure object")

    usco = None
    for key in ("usco_audit", "usco", "human_authorship"):
        if key in manifest:
            usco = manifest[key]
            break
    if not isinstance(usco, dict):
        errors.append("provenance_manifest.json missing usco_audit/human_authorship object")

    any_ai_asset = False
    for idx, entry in enumerate(entries):
        if not isinstance(entry, dict):
            errors.append(f"Manifest entry[{idx}] must be an object")
            continue
        if "asset_id" in entry:
            ident = entry["asset_id"]
        elif "uuid" in entry:
            ident = entry["uuid"]
        else:
            ident = entry.get("path") or entry.get("name")
        if not isinstance(ident, str) or not ident.strip():
            errors.append(f"Manifest entry[{idx}] missing asset identifier/path")

        if "asset_id" in entry:
            aid = entry["asset_id"]
        elif "uuid" in entry:
            aid = entry["uuid"]
        else:
            aid = None
        if aid is not None and (not isinstance(aid, str) or not is_valid_uuid128(aid)):
            errors.append(f"Manifest entry[{idx}] invalid 128-bit UUID: {aid!r}")

        has_ai_prov_key = "ai_provenance" in entry
        raw_prov = entry.get("ai_provenance")
        if has_ai_prov_key and not isinstance(raw_prov, dict):
            errors.append(
                f"Manifest entry[{idx}].ai_provenance must be an object, got {type(raw_prov).__name__}"
            )
            prov: dict[str, Any] = {}
        elif isinstance(raw_prov, dict):
            prov = raw_prov
        else:
            prov = entry

        ai_flag = prov.get("ai_generated")
        origin_raw = prov.get("origin") if "origin" in prov else prov.get("source")
        origin = str(origin_raw or "").lower()
        if ai_flag is True or ("ai" in origin and origin != "human_only"):
            any_ai_asset = True
        if "origin" not in prov and "ai_generated" not in prov and "human_authored" not in prov:
            errors.append(f"Manifest entry[{idx}] missing provenance classification")

    if isinstance(steam, dict) and any_ai_asset:
        for flag_key in _STEAM_AI_DISCLOSURE_FLAG_KEYS:
            if flag_key in steam and steam[flag_key] is False:
                errors.append(f"Steam disclosure flag '{flag_key}' is False despite AI-generated assets present")
        if not any(steam.get(flag_key) is True for flag_key in _STEAM_AI_DISCLOSURE_FLAG_KEYS):
            errors.append(
                "Steam disclosure must include a True AI disclosure flag (e.g. uses_generative_ai: true) "
                "when AI-assisted/AI-generated assets are present"
            )

    return len(errors) == 0, errors


@dataclass(frozen=True)
class WavInfo:
    audio_format: int
    channels: int
    sample_rate: int
    byte_rate: int
    block_align: int
    bits_per_sample: int
    data_size: int
    frame_count: int
    duration_s: float
    peak_amplitude: float
    rms_dbfs: float


def parse_wav(path_or_bytes: Path | bytes) -> WavInfo:
    """Parse a RIFF/WAVE file or buffer, inspecting format, duration, peak, and RMS dBFS."""
    data = Path(path_or_bytes).read_bytes() if isinstance(path_or_bytes, (Path, str)) else bytes(path_or_bytes)
    if len(data) < 12 or data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError("Invalid RIFF/WAVE header")
    riff_size = struct.unpack_from("<I", data, 4)[0]
    actual_riff_payload = len(data) - 8
    if len(data) < 44:
        raise ValueError(f"Truncated WAV payload ({len(data)} bytes)")
    if riff_size < 4 or riff_size > actual_riff_payload:
        raise ValueError(f"Invalid WAV riff_size={riff_size} for {len(data)} bytes (expected <= {actual_riff_payload})")
    riff_end = 8 + riff_size

    if riff_end < len(data):
        if (riff_size & 1) == 1 and len(data) == riff_end + 1 and data[riff_end:] == b"\x00":
            pass
        else:
            t_cur = riff_end
            while t_cur + 8 <= len(data):
                t_id = data[t_cur : t_cur + 4]
                (t_sz,) = struct.unpack_from("<I", data, t_cur + 4)
                if not all(32 <= b <= 126 for b in t_id):
                    raise ValueError(f"WAV riff_size={riff_size} mismatch with invalid trailing chunk {t_id!r}")
                t_end = t_cur + 8 + t_sz
                if t_end > len(data):
                    raise ValueError(f"WAV riff_size={riff_size} mismatch with truncated trailing chunk {t_id!r}")
                t_cur = t_end + (t_sz & 1)
            if t_cur < len(data):
                raise ValueError(
                    f"WAV riff_size={riff_size} mismatch with unparsed trailing bytes ({len(data) - t_cur} bytes)"
                )

    fmt_vals: tuple[int, int, int, int, int, int] | None = None
    data_payload = b""
    found_data = False
    cursor = 12
    while cursor + 8 <= riff_end:
        chunk_id = data[cursor : cursor + 4]
        (chunk_size,) = struct.unpack_from("<I", data, cursor + 4)
        cursor += 8
        chunk_end = cursor + chunk_size
        if chunk_end > riff_end:
            raise ValueError(f"Truncated WAV chunk {chunk_id!r} (needs {chunk_end}, riff_end={riff_end})")
        if chunk_id == b"fmt ":
            if chunk_size < 16:
                raise ValueError(f"WAV fmt chunk too small ({chunk_size} bytes)")
            fmt_vals = struct.unpack_from("<HHIIHH", data, cursor)
        elif chunk_id == b"data":
            data_payload = data[cursor:chunk_end]
            found_data = True
        cursor = chunk_end + (chunk_size & 1)

    if cursor < riff_end:
        raise ValueError(f"Unparsed trailing bytes inside WAV RIFF payload ({riff_end - cursor} bytes)")
    if fmt_vals is None:
        raise ValueError("Missing WAV 'fmt ' chunk")
    if not found_data:
        raise ValueError("Missing WAV 'data' chunk")

    audio_format, channels, sample_rate, byte_rate, block_align, bits_per_sample = fmt_vals
    if channels <= 0 or sample_rate <= 0 or block_align <= 0:
        raise ValueError(f"Invalid WAV stream params: ch={channels} sr={sample_rate} align={block_align}")

    data_size = len(data_payload)
    if data_size == 0:
        raise ValueError("WAV data chunk is empty")
    frame_count = data_size // block_align
    duration_s = frame_count / float(sample_rate)

    peak = 0.0
    sq_sum = 0.0
    sample_count = 0
    if audio_format == 1 and bits_per_sample == 16:
        sample_count = data_size // 2
        for (s,) in struct.iter_unpack("<h", data_payload[: sample_count * 2]):
            norm = abs(s) / 32768.0
            if norm > peak:
                peak = norm
            sq_sum += norm * norm
    elif audio_format == 3 and bits_per_sample == 32:
        sample_count = data_size // 4
        for (s,) in struct.iter_unpack("<f", data_payload[: sample_count * 4]):
            val = abs(s) if math.isfinite(s) else 0.0
            if val > peak:
                peak = val
            sq_sum += val * val

    if sample_count > 0 and sq_sum > 0.0:
        rms = math.sqrt(sq_sum / sample_count)
        rms_dbfs = 20.0 * math.log10(rms)
    else:
        rms_dbfs = -120.0

    return WavInfo(
        audio_format=audio_format,
        channels=channels,
        sample_rate=sample_rate,
        byte_rate=byte_rate,
        block_align=block_align,
        bits_per_sample=bits_per_sample,
        data_size=data_size,
        frame_count=frame_count,
        duration_s=duration_s,
        peak_amplitude=peak,
        rms_dbfs=rms_dbfs,
    )


def validate_vo_facs_json(
    path_or_obj: Path | str | dict[str, Any],
    *,
    target_lufs: float = -20.0,
    lufs_tolerance: float = 3.0,
) -> tuple[bool, list[str]]:
    """Validate VO loudness (LUFS) and timed 52-FACS lip-sync JSON output."""
    errors: list[str] = []
    try:
        doc = _load_json_input(path_or_obj, "vo_facs.json")
    except Exception as exc:
        return False, [f"Failed to parse VO/FACS JSON: {exc}"]

    lufs_val = None
    for key in ("integrated_lufs", "lufs"):
        if key in doc:
            lufs_val = doc[key]
            break
    if not isinstance(lufs_val, (int, float)) or not math.isfinite(float(lufs_val)):
        errors.append(f"Missing or non-finite integrated_lufs/lufs: {lufs_val!r}")
    else:
        if abs(float(lufs_val) - target_lufs) > lufs_tolerance:
            errors.append(
                f"LUFS {float(lufs_val):.2f} outside target {target_lufs:.2f}±{lufs_tolerance:.2f}"
            )

    words = doc.get("words") if "words" in doc else doc.get("word_timestamps")
    if not isinstance(words, list) or not words:
        errors.append("Missing or empty words/word_timestamps list")
    else:
        for idx, item in enumerate(words):
            if not isinstance(item, dict):
                errors.append(f"word[{idx}] must be an object")
                continue
            w = item.get("word") if "word" in item else item.get("text")
            st = item.get("start") if "start" in item else item.get("start_s")
            en = item.get("end") if "end" in item else item.get("end_s")
            if not isinstance(w, str) or not w.strip():
                errors.append(f"word[{idx}] missing text")
            if not isinstance(st, (int, float)) or not isinstance(en, (int, float)) or st < 0 or en < st:
                errors.append(f"word[{idx}] invalid timestamps start={st!r} end={en!r}")

    frames = (
        doc.get("facs_frames")
        if "facs_frames" in doc
        else (doc.get("frames") if "frames" in doc else doc.get("keyframes"))
    )
    if not isinstance(frames, list) or not frames:
        errors.append("Missing or empty facs_frames/frames/keyframes list")
    else:
        for idx, frame in enumerate(frames):
            if not isinstance(frame, dict):
                errors.append(f"facs_frame[{idx}] must be an object")
                continue
            t_val = frame.get("time") if "time" in frame else frame.get("time_s")
            if not isinstance(t_val, (int, float)) or not math.isfinite(float(t_val)) or float(t_val) < 0.0:
                errors.append(f"facs_frame[{idx}] invalid time={t_val!r}")
            weights = frame.get("weights") if "weights" in frame else frame.get("morphs")
            if isinstance(weights, list):
                if len(weights) != 52:
                    errors.append(f"facs_frame[{idx}] expected 52 FACS weights, got {len(weights)}")
                for w_idx, w_val in enumerate(weights):
                    if not isinstance(w_val, (int, float)) or not math.isfinite(float(w_val)) or not (0.0 <= float(w_val) <= 1.0):
                        errors.append(f"facs_frame[{idx}].weights[{w_idx}] out of [0,1]: {w_val!r}")
            elif isinstance(weights, dict):
                for k_name, w_val in weights.items():
                    if not isinstance(w_val, (int, float)) or not math.isfinite(float(w_val)) or not (0.0 <= float(w_val) <= 1.0):
                        errors.append(f"facs_frame[{idx}].weights[{k_name!r}] out of [0,1]: {w_val!r}")
            else:
                errors.append(f"facs_frame[{idx}] missing weights/morphs")

    return len(errors) == 0, errors


@dataclass(frozen=True)
class GlbInfo:
    version: int
    total_length: int
    gltf_json: dict[str, Any]
    chunks: list[tuple[str, int]]
    bin_size: int


def parse_glb(path_or_bytes: Path | bytes) -> GlbInfo:
    """Parse glTF 2.0 binary (``.glb``) header, JSON chunk, and optional BIN chunks."""
    data = Path(path_or_bytes).read_bytes() if isinstance(path_or_bytes, (Path, str)) else bytes(path_or_bytes)
    if len(data) < 20:
        raise ValueError(f"GLB too short ({len(data)} bytes)")
    magic, version, total_length = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF":
        raise ValueError(f"Invalid GLB magic {magic!r}, expected b'glTF'")
    if version != 2:
        raise ValueError(f"Unsupported GLB version {version}, expected 2")
    if total_length > len(data) or total_length < 20:
        raise ValueError(f"Invalid GLB total_length={total_length} for {len(data)} bytes")

    chunks: list[tuple[str, int]] = []
    gltf_json: dict[str, Any] | None = None
    bin_size = 0
    cursor = 12
    while cursor < total_length:
        if cursor + 8 > total_length:
            raise ValueError(f"Truncated GLB chunk header at offset {cursor}")
        chunk_len, chunk_type_raw = struct.unpack_from("<I4s", data, cursor)
        cursor += 8
        if cursor + chunk_len > total_length:
            raise ValueError(f"GLB chunk {chunk_type_raw!r} length {chunk_len} exceeds total_length {total_length}")
        chunk_payload = data[cursor : cursor + chunk_len]
        cursor += chunk_len
        chunk_name = chunk_type_raw.rstrip(b"\x00").decode("ascii", errors="replace")
        chunks.append((chunk_name, chunk_len))
        if chunk_type_raw == b"JSON" and gltf_json is None:
            parsed = json.loads(chunk_payload.decode("utf-8"))
            if not isinstance(parsed, dict):
                raise ValueError("GLB JSON chunk root must be an object")
            gltf_json = parsed
        elif chunk_type_raw == b"BIN\x00":
            bin_size += chunk_len

    if gltf_json is None:
        raise ValueError("GLB missing JSON chunk")

    return GlbInfo(
        version=version,
        total_length=total_length,
        gltf_json=gltf_json,
        chunks=chunks,
        bin_size=bin_size,
    )


def validate_glb(path_or_bytes: Path | bytes) -> tuple[bool, list[str]]:
    """Validate a ``.glb`` header, JSON chunk schema fundamentals, and buffer bounds."""
    errors: list[str] = []
    try:
        info = parse_glb(path_or_bytes)
    except Exception as exc:
        return False, [str(exc)]

    asset = info.gltf_json.get("asset")
    if not isinstance(asset, dict) or not str(asset.get("version", "")).startswith("2."):
        errors.append(f"Invalid glTF asset.version: {asset!r}")

    buffers = info.gltf_json.get("buffers", [])
    if isinstance(buffers, list) and buffers:
        first_buf = buffers[0]
        if isinstance(first_buf, dict) and "uri" not in first_buf:
            req_len = int(first_buf.get("byteLength", 0))
            if req_len > info.bin_size:
                errors.append(f"buffers[0].byteLength={req_len} exceeds GLB BIN chunk size {info.bin_size}")

    buffer_views = info.gltf_json.get("bufferViews", [])
    accessors = info.gltf_json.get("accessors", [])
    if isinstance(accessors, list):
        for idx, acc in enumerate(accessors):
            if isinstance(acc, dict) and "bufferView" in acc:
                bv_idx = acc["bufferView"]
                if not isinstance(bv_idx, int) or bv_idx < 0 or bv_idx >= len(buffer_views):
                    errors.append(f"accessor[{idx}] references out-of-range bufferView {bv_idx}")

    return len(errors) == 0, errors


_AETHER_SCENE_V1_RE = re.compile(r'^\s*aether_scene\s+v(\d+)\s+"([^"]+)"(.*)$')
_SCENE_LEGACY_RE = re.compile(r'^\s*scene\s+"([^"]+)"\s*\{')
_ENTITY_BLOCK_RE = re.compile(r'^\s*entity\s+(?:(\d+)\s+)?"([^"]+)"\s*\{')
_MAT_BLOCK_RE = re.compile(r'^\s*material\s+(?:(\d+)\s+)?"([^"]+)"\s*\{')
_LIGHT_BLOCK_RE = re.compile(r'^\s*light\s+"([^"]+)"\s*\{')


def parse_aether_scene_text(path_or_text: Path | str) -> dict[str, Any]:
    """Parse both ``aether_scene v1`` and ``scene "<name>"`` text ``.aether`` formats."""
    if isinstance(path_or_text, Path) or (
        isinstance(path_or_text, str) and "\n" not in path_or_text and Path(path_or_text).is_file()
    ):
        raw_text = Path(path_or_text).read_text(encoding="utf-8")
    else:
        raw_text = str(path_or_text)

    fmt = "unknown"
    scene_name = ""
    header_attrs: dict[str, str] = {}
    entities: list[dict[str, Any]] = []
    materials: list[dict[str, Any]] = []
    lights: list[dict[str, Any]] = []

    for line in raw_text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or stripped.startswith("//"):
            continue
        if fmt == "unknown":
            m_v1 = _AETHER_SCENE_V1_RE.match(stripped)
            if m_v1:
                fmt = f"aether_scene_v{m_v1.group(1)}"
                scene_name = m_v1.group(2)
                for kv in m_v1.group(3).split():
                    if "=" in kv:
                        k, v = kv.split("=", 1)
                        header_attrs[k] = v
                continue
            m_leg = _SCENE_LEGACY_RE.match(stripped)
            if m_leg:
                fmt = "scene_text_v1"
                scene_name = m_leg.group(1)
                continue

        m_ent = _ENTITY_BLOCK_RE.match(stripped)
        if m_ent:
            entities.append({"id": int(m_ent.group(1)) if m_ent.group(1) else None, "name": m_ent.group(2)})
            continue
        m_mat = _MAT_BLOCK_RE.match(stripped)
        if m_mat:
            materials.append({"id": int(m_mat.group(1)) if m_mat.group(1) else None, "name": m_mat.group(2)})
            continue
        m_lgt = _LIGHT_BLOCK_RE.match(stripped)
        if m_lgt:
            lights.append({"name": m_lgt.group(1)})
            continue

    uuids = [
        m.group(0)
        for m in re.finditer(
            r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b",
            raw_text,
        )
    ]
    return {
        "format": fmt,
        "scene_name": scene_name,
        "header_attrs": header_attrs,
        "entities": entities,
        "materials": materials,
        "lights": lights,
        "asset_ids": uuids,
        "raw_text": raw_text,
    }


_AETHER_V1_STRICT_RE = re.compile(
    r'^aether_scene\s+v1\s+"(?:[^"\\]|\\.)*"'
    r'(?:\s+(?:next_entity_id=\d+|next_material_id=\d+|active_camera=(?:\d+|none)))*\s*$'
)
_SCENE_LEGACY_STRICT_RE = re.compile(r'^scene\s+"(?:[^"\\]|\\.)*"\s*\{\s*$')
_WEATHER_OPEN_RE = re.compile(r'^weather\s*\{\s*$')
_MATERIAL_OPEN_RE = re.compile(r'^material\s+(?:\d+\s+)?"(?:[^"\\]|\\.)*"\s*\{\s*$')
_PREFAB_OPEN_RE = re.compile(r'^prefab\s+"(?:[^"\\]|\\.)*"\s*\{\s*$')
_ENTITY_OPEN_RE = re.compile(r'^entity\s+(?:\d+\s+)?"(?:[^"\\]|\\.)*"\s*\{\s*$')
_LIGHT_OPEN_RE = re.compile(r'^light\s+"(?:[^"\\]|\\.)*"\s*\{\s*$')
_CAMERA_OPEN_RE = re.compile(r'^camera\s*\{\s*$')
_NODE_OPEN_RE = re.compile(r'^node\s+\d+\s+"(?:[^"\\]|\\.)*"\s*\{\s*$')
_ENTITY_SUBBLOCK_RE = re.compile(
    r'^(mesh|light|camera|skeleton_pose|decal|water|prefab_instance|physics|nav|audio|script)\s*\{\s*$'
)
_PREFAB_SUBBLOCK_RE = re.compile(r'^(mesh|light|physics)\s*\{\s*$')

_AETHER_ATOM_PAT = (
    r'(?:"(?:[^"\\]|\\.)*"'
    r'|[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?'
    r'|[A-Za-z_][A-Za-z0-9_]*)'
)
_AETHER_ARRAY_PAT = rf'\[\s*(?:{_AETHER_ATOM_PAT}(?:\s*,\s*{_AETHER_ATOM_PAT})*\s*)?\]'
_AETHER_RHS_PAT = rf'(?:{_AETHER_ARRAY_PAT}|{_AETHER_ATOM_PAT})'
_AETHER_LEGACY_TRS_PAT = rf'{_AETHER_ARRAY_PAT}\s+rot\s+{_AETHER_ARRAY_PAT}\s+scale\s+{_AETHER_ARRAY_PAT}'

_AETHER_KV_RE = re.compile(rf'^[A-Za-z_][A-Za-z0-9_]*\s*=\s*(?:{_AETHER_LEGACY_TRS_PAT}|{_AETHER_RHS_PAT})\s*$')
_AETHER_MAT_TEX_RE = re.compile(r'^texture\s+"(?:[^"\\]|\\.)*"\s*=\s*"(?:[^"\\]|\\.)*"\s*$')
_AETHER_MAT_EDGE_RE = re.compile(r'^edge\s+\d+\s+"(?:[^"\\]|\\.)*"\s*->\s*\d+\s+"(?:[^"\\]|\\.)*"\s*$')
_AETHER_PARAM_RE = re.compile(rf'^param\s+"(?:[^"\\]|\\.)*"\s*=\s*{_AETHER_RHS_PAT}\s*$')
_AETHER_BONE_RE = re.compile(rf'^bone\[\d+\]\s*=\s*{_AETHER_ARRAY_PAT}\s*$')
_AETHER_OVERRIDE_RE = re.compile(r'^override\s+"(?:[^"\\]|\\.)*"\s*=\s*"(?:[^"\\]|\\.)*"\s*$')
_AETHER_VAR_RE = re.compile(rf'^var\s+"(?:[^"\\]|\\.)*"\s*=\s*{_AETHER_RHS_PAT}\s*$')


def validate_aether_scene_text(path_or_text: Path | str) -> tuple[bool, list[str]]:
    """Validate header, block/statement syntax, balanced braces, and absence of non-finite floats in an ``.aether`` scene."""
    errors: list[str] = []
    parsed = parse_aether_scene_text(path_or_text)
    raw_text = parsed["raw_text"]
    if parsed["format"] == "unknown":
        errors.append("Missing recognized .aether header (aether_scene v1 or scene \"...\")")

    depth = 0
    for idx, ch in enumerate(raw_text):
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth < 0:
                errors.append(f"Unmatched closing brace at char {idx}")
                break
    if depth > 0:
        errors.append(f"Unclosed braces remaining at EOF (depth={depth})")

    if re.search(r"(?<![A-Za-z_])(?:[+-]?(?:nan|inf|infinity))(?![A-Za-z_])", raw_text, re.IGNORECASE):
        errors.append("Non-finite float token found in .aether scene")

    fmt_mode: str | None = None
    block_stack: list[str] = []
    for line_no, line in enumerate(raw_text.splitlines(), start=1):
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or stripped.startswith("//"):
            continue

        if fmt_mode is None:
            if _AETHER_V1_STRICT_RE.match(stripped):
                fmt_mode = "aether_scene_v1"
                continue
            if _SCENE_LEGACY_STRICT_RE.match(stripped):
                fmt_mode = "scene_text_v1"
                block_stack.append("scene")
                continue
            errors.append(f"Line {line_no}: invalid or unrecognized .aether header/statement: {stripped!r}")
            break

        if stripped == "}":
            if not block_stack:
                errors.append(f"Line {line_no}: unexpected closing brace '}}' at top level")
                break
            block_stack.pop()
            continue

        ctx = block_stack[-1] if block_stack else "top"
        if ctx == "top":
            if fmt_mode == "aether_scene_v1":
                if _WEATHER_OPEN_RE.match(stripped):
                    block_stack.append("weather")
                elif _MATERIAL_OPEN_RE.match(stripped):
                    block_stack.append("material")
                elif _PREFAB_OPEN_RE.match(stripped):
                    block_stack.append("prefab")
                elif _ENTITY_OPEN_RE.match(stripped):
                    block_stack.append("entity")
                else:
                    errors.append(f"Line {line_no}: unrecognized top-level statement: {stripped!r}")
            else:
                if _SCENE_LEGACY_STRICT_RE.match(stripped):
                    block_stack.append("scene")
                else:
                    errors.append(f"Line {line_no}: unrecognized top-level statement after scene block: {stripped!r}")
        elif ctx == "scene":
            if _ENTITY_OPEN_RE.match(stripped):
                block_stack.append("entity")
            elif _MATERIAL_OPEN_RE.match(stripped):
                block_stack.append("material")
            elif _LIGHT_OPEN_RE.match(stripped):
                block_stack.append("light")
            elif _CAMERA_OPEN_RE.match(stripped):
                block_stack.append("camera")
            elif _WEATHER_OPEN_RE.match(stripped):
                block_stack.append("weather")
            elif _PREFAB_OPEN_RE.match(stripped):
                block_stack.append("prefab")
            else:
                errors.append(f"Line {line_no}: unrecognized statement inside scene block: {stripped!r}")
        elif ctx == "material":
            if _NODE_OPEN_RE.match(stripped):
                block_stack.append("mat_node")
            elif _AETHER_MAT_EDGE_RE.match(stripped) or _AETHER_MAT_TEX_RE.match(stripped) or _AETHER_KV_RE.match(stripped):
                pass
            else:
                errors.append(f"Line {line_no}: unrecognized statement inside material block: {stripped!r}")
        elif ctx == "mat_node":
            if not _AETHER_PARAM_RE.match(stripped):
                errors.append(f"Line {line_no}: unrecognized statement inside material node block: {stripped!r}")
        elif ctx == "prefab":
            if _NODE_OPEN_RE.match(stripped):
                block_stack.append("prefab_node")
            else:
                errors.append(f"Line {line_no}: unrecognized statement inside prefab block: {stripped!r}")
        elif ctx == "prefab_node":
            m_sub = _PREFAB_SUBBLOCK_RE.match(stripped)
            if m_sub:
                block_stack.append(m_sub.group(1))
            elif _AETHER_KV_RE.match(stripped):
                pass
            else:
                errors.append(f"Line {line_no}: unrecognized statement inside prefab node block: {stripped!r}")
        elif ctx == "entity":
            m_sub = _ENTITY_SUBBLOCK_RE.match(stripped)
            if m_sub:
                block_stack.append(m_sub.group(1))
            elif _AETHER_KV_RE.match(stripped):
                pass
            else:
                errors.append(f"Line {line_no}: unrecognized statement inside entity block: {stripped!r}")
        elif ctx == "skeleton_pose":
            if not (_AETHER_BONE_RE.match(stripped) or _AETHER_KV_RE.match(stripped)):
                errors.append(f"Line {line_no}: unrecognized statement inside skeleton_pose block: {stripped!r}")
        elif ctx == "prefab_instance":
            if not (_AETHER_OVERRIDE_RE.match(stripped) or _AETHER_KV_RE.match(stripped)):
                errors.append(f"Line {line_no}: unrecognized statement inside prefab_instance block: {stripped!r}")
        elif ctx == "script":
            if not (_AETHER_VAR_RE.match(stripped) or _AETHER_KV_RE.match(stripped)):
                errors.append(f"Line {line_no}: unrecognized statement inside script block: {stripped!r}")
        else:
            if not _AETHER_KV_RE.match(stripped):
                errors.append(f"Line {line_no}: unrecognized statement inside {ctx} block: {stripped!r}")

    return len(errors) == 0, errors
