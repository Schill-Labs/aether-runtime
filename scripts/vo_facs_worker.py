#!/usr/bin/env python3
"""Local offline VO + 52-FACS lip-sync worker for Aether Engine (P10).

Synthesizes speech with Kokoro-82M (or ingests existing audio), normalizes
loudness to target LUFS via two-pass ffmpeg EBU R128 `loudnorm`, extracts
monotonic word timestamps via `faster-whisper`, and computes 52 ARKit/FACS
blendshape curves aligned to `crates/aether-core/src/character_ai.rs`.
"""

from __future__ import annotations

import argparse
import glob
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    import numpy as np
    import soundfile as sf
    import torch
    from faster_whisper import WhisperModel
    from kokoro import KModel, KPipeline

np: Any = None
sf: Any = None
torch: Any = None
WhisperModel: Any = None
KModel: Any = None
KPipeline: Any = None


def _ensure_audio_deps() -> None:
    global np, sf
    if np is None:
        import numpy as _np

        np = _np
    if sf is None:
        import soundfile as _sf

        sf = _sf


def _configure_offline_hf_if_cached(need_tts: bool) -> None:
    if os.environ.get("HF_HUB_OFFLINE"):
        return
    try:
        whisper_snap = find_snapshot_dir(WHISPER_REPO_ID, ("config.json", "model.bin"))
        kokoro_snap = (
            find_snapshot_dir(KOKORO_REPO_ID, ("config.json", "kokoro-v1_0.pth"))
            if need_tts
            else None
        )
        anchor = kokoro_snap or whisper_snap
        cache_root = anchor.parent.parent
        if not os.environ.get("HF_HUB_CACHE"):
            os.environ["HF_HUB_CACHE"] = str(cache_root)
        os.environ["HF_HUB_OFFLINE"] = "1"
    except FileNotFoundError:
        pass


def _ensure_ml_deps(need_tts: bool) -> None:
    global torch, WhisperModel, KModel, KPipeline
    _configure_offline_hf_if_cached(need_tts=need_tts)
    _ensure_audio_deps()
    if torch is None:
        import torch as _torch

        torch = _torch
    if WhisperModel is None:
        from faster_whisper import WhisperModel as _WhisperModel

        WhisperModel = _WhisperModel
    if need_tts and (KModel is None or KPipeline is None):
        from kokoro import KModel as _KModel, KPipeline as _KPipeline

        KModel = _KModel
        KPipeline = _KPipeline

# Canonical 52 ARKit / FACS channels matching crates/aether-core/src/character_ai.rs:13-66
FACS_CHANNELS: tuple[str, ...] = (
    "browDownLeft",        # 0
    "browDownRight",       # 1
    "browInnerUp",         # 2
    "browOuterUpLeft",     # 3
    "browOuterUpRight",    # 4
    "cheekPuff",           # 5
    "cheekSquintLeft",     # 6
    "cheekSquintRight",    # 7
    "eyeBlinkLeft",        # 8
    "eyeBlinkRight",       # 9
    "eyeLookDownLeft",     # 10
    "eyeLookDownRight",    # 11
    "eyeLookInLeft",       # 12
    "eyeLookInRight",      # 13
    "eyeLookOutLeft",      # 14
    "eyeLookOutRight",     # 15
    "eyeLookUpLeft",       # 16
    "eyeLookUpRight",      # 17
    "eyeSquintLeft",       # 18
    "eyeSquintRight",      # 19
    "eyeWideLeft",         # 20
    "eyeWideRight",        # 21
    "jawForward",          # 22
    "jawLeft",             # 23
    "jawOpen",             # 24
    "jawRight",            # 25
    "mouthClose",          # 26
    "mouthDimpleLeft",     # 27
    "mouthDimpleRight",    # 28
    "mouthFrownLeft",      # 29
    "mouthFrownRight",     # 30
    "mouthFunnel",         # 31
    "mouthLeft",           # 32
    "mouthLowerDownLeft",  # 33
    "mouthLowerDownRight", # 34
    "mouthPressLeft",      # 35
    "mouthPressRight",     # 36
    "mouthPucker",         # 37
    "mouthRight",          # 38
    "mouthRollLower",      # 39
    "mouthRollUpper",      # 40
    "mouthShrugLower",     # 41
    "mouthShrugUpper",     # 42
    "mouthSmileLeft",      # 43
    "mouthSmileRight",     # 44
    "mouthStretchLeft",    # 45
    "mouthStretchRight",   # 46
    "mouthUpperUpLeft",    # 47
    "mouthUpperUpRight",   # 48
    "noseSneerLeft",       # 49
    "noseSneerRight",      # 50
    "tongueOut",           # 51
)

FACS_INDEX: dict[str, int] = {name: idx for idx, name in enumerate(FACS_CHANNELS)}

KOKORO_REPO_ID = "hexgrad/Kokoro-82M"
WHISPER_REPO_ID = "Systran/faster-whisper-tiny.en"
DEFAULT_VOICE = "af_heart"
TARGET_SAMPLE_RATE = 24000


def _candidate_user_homes() -> list[Path]:
    homes: list[Path] = []
    for raw in (os.environ.get("HOME"), os.environ.get("USERPROFILE")):
        if raw:
            homes.append(Path(raw))
    try:
        homes.append(Path.home())
    except Exception:
        pass
    sys_drive = os.environ.get("SystemDrive", "C:")
    username = os.environ.get("USERNAME") or os.environ.get("USER") or ""
    if username:
        homes.append(Path(f"{sys_drive}/Users/{username}"))
    deduped: list[Path] = []
    seen: set[str] = set()
    for h in homes:
        key = str(h).lower()
        if key not in seen:
            seen.add(key)
            deduped.append(h)
    return deduped


def find_hf_cache_dirs() -> list[Path]:
    candidates: list[Path] = []
    if os.environ.get("HF_HUB_CACHE"):
        candidates.append(Path(os.environ["HF_HUB_CACHE"]))
    if os.environ.get("HF_HOME"):
        candidates.append(Path(os.environ["HF_HOME"]) / "hub")
    for home in _candidate_user_homes():
        candidates.append(home / ".cache" / "huggingface" / "hub")
    out: list[Path] = []
    seen: set[str] = set()
    for c in candidates:
        key = str(c).lower()
        if key not in seen and c.is_dir():
            seen.add(key)
            out.append(c)
    return out


def find_snapshot_dir(repo_slug: str, required_files: tuple[str, ...]) -> Path:
    repo_dir_name = "models--" + repo_slug.replace("/", "--")
    for cache_dir in find_hf_cache_dirs():
        repo_root = cache_dir / repo_dir_name
        if not repo_root.is_dir():
            continue
        snaps_dir = repo_root / "snapshots"
        if not snaps_dir.is_dir():
            continue
        ordered_snaps: list[Path] = []
        ref_main = repo_root / "refs" / "main"
        if ref_main.is_file():
            rev = ref_main.read_text(encoding="utf-8", errors="ignore").strip()
            if rev and (snaps_dir / rev).is_dir():
                ordered_snaps.append(snaps_dir / rev)
        for p in sorted(snaps_dir.iterdir(), key=lambda x: x.stat().st_mtime, reverse=True):
            if p.is_dir() and p not in ordered_snaps:
                ordered_snaps.append(p)
        for snap in ordered_snaps:
            if all((snap / req).is_file() for req in required_files):
                return snap
    raise FileNotFoundError(
        f"Offline HuggingFace snapshot for '{repo_slug}' not found in {find_hf_cache_dirs()}"
    )


def find_ffmpeg() -> str:
    env_bin = os.environ.get("FFMPEG_BIN")
    if env_bin and Path(env_bin).is_file():
        return env_bin
    which_bin = shutil.which("ffmpeg")
    if which_bin:
        return which_bin

    search_roots: list[Path] = []
    if os.environ.get("LOCALAPPDATA"):
        search_roots.append(Path(os.environ["LOCALAPPDATA"]) / "Microsoft" / "WinGet")
    for home in _candidate_user_homes():
        search_roots.append(home / "AppData" / "Local" / "Microsoft" / "WinGet")

    for root in search_roots:
        link_exe = root / "Links" / "ffmpeg.exe"
        if link_exe.is_file():
            return str(link_exe)
        pkg_dir = root / "Packages"
        if pkg_dir.is_dir():
            matches = glob.glob(str(pkg_dir / "Gyan.FFmpeg*" / "**" / "ffmpeg.exe"), recursive=True)
            if matches:
                return matches[0]

    for fixed in (r"C:\ffmpeg\bin\ffmpeg.exe", r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"):
        if Path(fixed).is_file():
            return fixed

    raise FileNotFoundError("ffmpeg executable not found on PATH or WinGet packages")


def resolve_voice_path(kokoro_snap: Path, requested_voice: str) -> tuple[Path, str]:
    voice = (requested_voice or DEFAULT_VOICE).strip()
    if voice.endswith(".pt") and Path(voice).is_file():
        return Path(voice), Path(voice).stem

    voices_dir = kokoro_snap / "voices"
    candidate = voices_dir / f"{voice}.pt"
    if candidate.is_file():
        return candidate, voice

    fallback = voices_dir / f"{DEFAULT_VOICE}.pt"
    if not fallback.is_file() and voices_dir.is_dir():
        pts = sorted(voices_dir.glob("*.pt"))
        if pts:
            fallback = pts[0]
    if not fallback.is_file():
        raise FileNotFoundError(f"No Kokoro voice .pt files found in {voices_dir}")

    print(
        f"WARNING: unknown voice '{voice}', falling back to default '{fallback.stem}'",
        file=sys.stderr,
    )
    return fallback, fallback.stem


def load_models(need_tts: bool) -> tuple[KPipeline | None, Path | None, WhisperModel]:
    _ensure_ml_deps(need_tts=need_tts)
    pipeline: KPipeline | None = None
    kokoro_snap: Path | None = None
    if need_tts:
        kokoro_snap = find_snapshot_dir(KOKORO_REPO_ID, ("config.json", "kokoro-v1_0.pth"))
        kmodel = (
            KModel(
                repo_id=KOKORO_REPO_ID,
                config=str(kokoro_snap / "config.json"),
                model=str(kokoro_snap / "kokoro-v1_0.pth"),
            )
            .to("cpu")
            .eval()
        )
        pipeline = KPipeline(
            lang_code="a",
            repo_id=KOKORO_REPO_ID,
            model=kmodel,
            device="cpu",
        )

    whisper_snap = find_snapshot_dir(WHISPER_REPO_ID, ("config.json", "model.bin"))
    whisper = WhisperModel(
        str(whisper_snap),
        device="cpu",
        compute_type="int8",
        local_files_only=True,
    )
    return pipeline, kokoro_snap, whisper


def synthesize_kokoro(pipeline: KPipeline, text: str, voice_pt: Path) -> tuple[np.ndarray, int]:
    _ensure_ml_deps(need_tts=True)
    chunks: list[np.ndarray] = []
    with torch.no_grad():
        for result in pipeline(text, voice=str(voice_pt), speed=1.0):
            if result.audio is not None:
                arr = result.audio.detach().cpu().numpy().astype(np.float32, copy=False)
                if arr.size > 0:
                    chunks.append(arr.reshape(-1))
    if not chunks:
        raise RuntimeError("Kokoro-82M synthesized zero audio samples")
    audio = np.concatenate(chunks, axis=0)
    audio = np.nan_to_num(audio, nan=0.0, posinf=1.0, neginf=-1.0)
    return audio, TARGET_SAMPLE_RATE


def _parse_loudnorm_json(stderr_text: str) -> dict[str, Any]:
    matches = re.findall(r"\{[^{}]*\"input_i\"[^{}]*\}", stderr_text, flags=re.DOTALL)
    if not matches:
        raise RuntimeError(f"ffmpeg loudnorm JSON stats missing from stderr:\n{stderr_text[-800:]}")
    return json.loads(matches[-1])


def _safe_float(val: Any) -> float | None:
    if val is None:
        return None
    if isinstance(val, (int, float)):
        f = float(val)
        return f if math.isfinite(f) else None
    s = str(val).strip().lower()
    if s in ("", "-inf", "inf", "+inf", "nan", "-nan"):
        return None
    try:
        f = float(s)
        return f if math.isfinite(f) else None
    except ValueError:
        return None


def _run_ffmpeg(cmd: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )


def normalize_audio_lufs(
    ffmpeg_bin: str,
    raw_wav: Path,
    out_wav: Path,
    target_lufs: float,
) -> tuple[float, bool]:
    """Run two-pass ffmpeg EBU R128 loudnorm emitting 24kHz mono PCM16 WAV."""
    _ensure_audio_deps()
    samples, _sr = sf.read(str(raw_wav), dtype="float32", always_2d=False)
    samples = np.asarray(samples, dtype=np.float32)
    samples = np.nan_to_num(samples, nan=0.0, posinf=1.0, neginf=-1.0)
    peak = float(np.max(np.abs(samples))) if samples.size > 0 else 0.0

    out_wav.parent.mkdir(parents=True, exist_ok=True)
    if peak <= 1.0e-7:
        res = _run_ffmpeg(
            [
                ffmpeg_bin,
                "-hide_banner",
                "-y",
                "-i",
                str(raw_wav),
                "-fflags",
                "+bitexact",
                "-ar",
                str(TARGET_SAMPLE_RATE),
                "-ac",
                "1",
                "-c:a",
                "pcm_s16le",
                str(out_wav),
            ]
        )
        if res.returncode != 0:
            raise RuntimeError(f"ffmpeg failed on silent audio: {res.stderr.strip()}")
        return -70.0, True

    pass1 = _run_ffmpeg(
        [
            ffmpeg_bin,
            "-hide_banner",
            "-y",
            "-i",
            str(raw_wav),
            "-af",
            f"loudnorm=I={target_lufs:.2f}:TP=-1.5:LRA=11:print_format=json",
            "-f",
            "null",
            "-",
        ]
    )
    if pass1.returncode != 0:
        raise RuntimeError(f"ffmpeg loudnorm pass1 failed: {pass1.stderr.strip()}")
    stats1 = _parse_loudnorm_json(pass1.stderr)
    in_i = _safe_float(stats1.get("input_i"))
    in_tp = _safe_float(stats1.get("input_tp"))
    in_lra = _safe_float(stats1.get("input_lra"))
    in_thresh = _safe_float(stats1.get("input_thresh"))
    offset = _safe_float(stats1.get("target_offset"))

    if in_i is None or in_tp is None or in_lra is None or in_thresh is None or offset is None:
        res = _run_ffmpeg(
            [
                ffmpeg_bin,
                "-hide_banner",
                "-y",
                "-i",
                str(raw_wav),
                "-fflags",
                "+bitexact",
                "-ar",
                str(TARGET_SAMPLE_RATE),
                "-ac",
                "1",
                "-c:a",
                "pcm_s16le",
                str(out_wav),
            ]
        )
        if res.returncode != 0:
            raise RuntimeError(f"ffmpeg fallback copy failed: {res.stderr.strip()}")
        return -70.0, True

    af_pass2 = (
        f"loudnorm=I={target_lufs:.2f}:TP=-1.5:LRA=11:"
        f"measured_I={in_i:.2f}:measured_TP={in_tp:.2f}:"
        f"measured_LRA={in_lra:.2f}:measured_thresh={in_thresh:.2f}:"
        f"offset={offset:.2f}:linear=true:print_format=json"
    )
    pass2 = _run_ffmpeg(
        [
            ffmpeg_bin,
            "-hide_banner",
            "-y",
            "-i",
            str(raw_wav),
            "-af",
            af_pass2,
            "-fflags",
            "+bitexact",
            "-ar",
            str(TARGET_SAMPLE_RATE),
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            str(out_wav),
        ]
    )
    if pass2.returncode != 0:
        raise RuntimeError(f"ffmpeg loudnorm pass2 failed: {pass2.stderr.strip()}")

    stats2 = _parse_loudnorm_json(pass2.stderr)
    out_i = _safe_float(stats2.get("output_i"))

    # On very short utterances (< 1.5s), EBU R128 gating can drift slightly; trim linearly if > 2.0 LU off
    if out_i is None or abs(out_i - target_lufs) > 2.0:
        norm_samples, norm_sr = sf.read(str(out_wav), dtype="float32", always_2d=False)
        norm_samples = np.asarray(norm_samples, dtype=np.float32)
        if out_i is not None and norm_samples.size > 0:
            gain_db = target_lufs - out_i
            gain_lin = 10.0 ** (gain_db / 20.0)
            max_tp_lin = 10.0 ** (-1.5 / 20.0)
            adjusted = np.clip(norm_samples * gain_lin, -max_tp_lin, max_tp_lin)
            sf.write(str(out_wav), adjusted, norm_sr, subtype="PCM_16")
            remeas = _run_ffmpeg(
                [
                    ffmpeg_bin,
                    "-hide_banner",
                    "-y",
                    "-i",
                    str(out_wav),
                    "-af",
                    f"loudnorm=I={target_lufs:.2f}:TP=-1.5:LRA=11:print_format=json",
                    "-f",
                    "null",
                    "-",
                ]
            )
            if remeas.returncode == 0:
                try:
                    out_i = _safe_float(_parse_loudnorm_json(remeas.stderr).get("input_i")) or out_i
                except Exception:
                    pass

    if out_i is None:
        out_i = float(target_lufs)
    return round(float(out_i), 3), False


def load_and_validate_input_audio(
    ffmpeg_bin: str,
    input_path: Path,
    decoded_wav: Path,
) -> Path:
    _ensure_audio_deps()
    if not input_path.is_file() or input_path.stat().st_size == 0:
        raise ValueError(f"audio file does not exist or is empty: '{input_path}'")

    # Try direct soundfile decode first, then verify/convert via ffmpeg
    sf_err: Exception | None = None
    try:
        samples, sr = sf.read(str(input_path), dtype="float32", always_2d=False)
        arr = np.asarray(samples, dtype=np.float32)
        if sr <= 0 or arr.size == 0:
            raise ValueError("empty audio stream")
        if arr.ndim == 2:
            arr = np.mean(arr, axis=1)
        arr = np.nan_to_num(arr, nan=0.0, posinf=1.0, neginf=-1.0)
        sf.write(str(decoded_wav), arr, int(sr), subtype="PCM_16")
        return decoded_wav
    except Exception as exc:
        sf_err = exc

    res = _run_ffmpeg(
        [
            ffmpeg_bin,
            "-v",
            "error",
            "-y",
            "-i",
            str(input_path),
            "-fflags",
            "+bitexact",
            "-ar",
            str(TARGET_SAMPLE_RATE),
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            str(decoded_wav),
        ]
    )
    if res.returncode != 0 or not decoded_wav.is_file() or decoded_wav.stat().st_size <= 44:
        detail = res.stderr.strip() or str(sf_err)
        raise ValueError(f"failed to decode audio '{input_path}': {detail}")
    return decoded_wav


def transcribe_words(
    whisper: WhisperModel,
    wav_path: Path,
    duration_s: float,
    source_text: str | None,
    is_silence: bool,
) -> list[dict[str, Any]]:
    words: list[dict[str, Any]] = []
    if not is_silence:
        segments, _info = whisper.transcribe(
            str(wav_path),
            word_timestamps=True,
            language="en",
            vad_filter=False,
        )
        prev_start = 0.0
        for seg in segments:
            for w in seg.words or []:
                token = (w.word or "").strip()
                if not token:
                    continue
                raw_st = float(w.start) if w.start is not None and math.isfinite(float(w.start)) else prev_start
                raw_en = float(w.end) if w.end is not None and math.isfinite(float(w.end)) else raw_st
                st = max(prev_start, min(raw_st, duration_s))
                en = max(st, min(raw_en, duration_s))
                words.append(
                    {
                        "word": token,
                        "start": round(st, 4),
                        "end": round(en, 4),
                    }
                )
                prev_start = st

    if not words and not is_silence and source_text:
        tokens = re.findall(r"[A-Za-z0-9']+", source_text)
        if tokens:
            span = max(0.05, duration_s - 0.04)
            step = span / len(tokens)
            for idx, tok in enumerate(tokens):
                st = 0.02 + idx * step
                en = min(duration_s, st + step * 0.9)
                words.append(
                    {
                        "word": tok,
                        "start": round(st, 4),
                        "end": round(max(st, en), 4),
                    }
                )
    return words


def _apply_viseme_char(weights: list[float], ch: str, energy: float) -> None:
    c = ch.lower()
    if c in ("a",):
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.78 * energy)
        weights[FACS_INDEX["mouthLowerDownLeft"]] = max(weights[FACS_INDEX["mouthLowerDownLeft"]], 0.42 * energy)
        weights[FACS_INDEX["mouthLowerDownRight"]] = max(weights[FACS_INDEX["mouthLowerDownRight"]], 0.42 * energy)
        weights[FACS_INDEX["mouthUpperUpLeft"]] = max(weights[FACS_INDEX["mouthUpperUpLeft"]], 0.22 * energy)
        weights[FACS_INDEX["mouthUpperUpRight"]] = max(weights[FACS_INDEX["mouthUpperUpRight"]], 0.22 * energy)
    elif c in ("e", "i", "y"):
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.36 * energy)
        weights[FACS_INDEX["mouthSmileLeft"]] = max(weights[FACS_INDEX["mouthSmileLeft"]], 0.48 * energy)
        weights[FACS_INDEX["mouthSmileRight"]] = max(weights[FACS_INDEX["mouthSmileRight"]], 0.48 * energy)
        weights[FACS_INDEX["mouthStretchLeft"]] = max(weights[FACS_INDEX["mouthStretchLeft"]], 0.34 * energy)
        weights[FACS_INDEX["mouthStretchRight"]] = max(weights[FACS_INDEX["mouthStretchRight"]], 0.34 * energy)
    elif c in ("o", "u", "w", "q"):
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.42 * energy)
        weights[FACS_INDEX["mouthFunnel"]] = max(weights[FACS_INDEX["mouthFunnel"]], 0.68 * energy)
        weights[FACS_INDEX["mouthPucker"]] = max(weights[FACS_INDEX["mouthPucker"]], 0.62 * energy)
    elif c in ("b", "m", "p"):
        weights[FACS_INDEX["mouthClose"]] = max(weights[FACS_INDEX["mouthClose"]], 0.72 * energy)
        weights[FACS_INDEX["mouthPressLeft"]] = max(weights[FACS_INDEX["mouthPressLeft"]], 0.45 * energy)
        weights[FACS_INDEX["mouthPressRight"]] = max(weights[FACS_INDEX["mouthPressRight"]], 0.45 * energy)
        weights[FACS_INDEX["mouthRollLower"]] = max(weights[FACS_INDEX["mouthRollLower"]], 0.28 * energy)
        weights[FACS_INDEX["mouthRollUpper"]] = max(weights[FACS_INDEX["mouthRollUpper"]], 0.24 * energy)
        weights[FACS_INDEX["jawOpen"]] = min(weights[FACS_INDEX["jawOpen"]], 0.12)
    elif c in ("f", "v"):
        weights[FACS_INDEX["mouthRollLower"]] = max(weights[FACS_INDEX["mouthRollLower"]], 0.56 * energy)
        weights[FACS_INDEX["mouthUpperUpLeft"]] = max(weights[FACS_INDEX["mouthUpperUpLeft"]], 0.32 * energy)
        weights[FACS_INDEX["mouthUpperUpRight"]] = max(weights[FACS_INDEX["mouthUpperUpRight"]], 0.32 * energy)
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.16 * energy)
    elif c in ("l", "t", "d", "n"):
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.32 * energy)
        weights[FACS_INDEX["tongueOut"]] = max(weights[FACS_INDEX["tongueOut"]], 0.18 * energy)
        weights[FACS_INDEX["mouthStretchLeft"]] = max(weights[FACS_INDEX["mouthStretchLeft"]], 0.20 * energy)
        weights[FACS_INDEX["mouthStretchRight"]] = max(weights[FACS_INDEX["mouthStretchRight"]], 0.20 * energy)
    elif c in ("s", "z", "c", "x"):
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.24 * energy)
        weights[FACS_INDEX["mouthStretchLeft"]] = max(weights[FACS_INDEX["mouthStretchLeft"]], 0.40 * energy)
        weights[FACS_INDEX["mouthStretchRight"]] = max(weights[FACS_INDEX["mouthStretchRight"]], 0.40 * energy)
        weights[FACS_INDEX["mouthSmileLeft"]] = max(weights[FACS_INDEX["mouthSmileLeft"]], 0.22 * energy)
        weights[FACS_INDEX["mouthSmileRight"]] = max(weights[FACS_INDEX["mouthSmileRight"]], 0.22 * energy)
    else:
        weights[FACS_INDEX["jawOpen"]] = max(weights[FACS_INDEX["jawOpen"]], 0.38 * energy)
        weights[FACS_INDEX["mouthFunnel"]] = max(weights[FACS_INDEX["mouthFunnel"]], 0.18 * energy)


def generate_facs_frames(
    wav_path: Path,
    words: list[dict[str, Any]],
    fps: float,
    is_silence: bool,
) -> tuple[list[dict[str, Any]], float]:
    _ensure_audio_deps()
    samples, sr = sf.read(str(wav_path), dtype="float32", always_2d=False)
    arr = np.asarray(samples, dtype=np.float32)
    if arr.ndim == 2:
        arr = np.mean(arr, axis=1)
    arr = np.nan_to_num(arr, nan=0.0, posinf=1.0, neginf=-1.0)
    duration_s = float(arr.size) / float(sr) if sr > 0 else 0.0
    frame_count = max(1, int(math.ceil(duration_s * fps)))

    if is_silence or arr.size == 0:
        zero_weights = [0.0] * len(FACS_CHANNELS)
        frames = [
            {"time": round(i / fps, 4), "weights": list(zero_weights)}
            for i in range(frame_count)
        ]
        return frames, round(duration_s, 4)

    win_half = max(1, int(sr / max(fps, 1.0)))
    raw_rms: list[float] = []
    for i in range(frame_count):
        center = int((i / fps) * sr)
        lo = max(0, center - win_half)
        hi = min(arr.size, center + win_half)
        if hi <= lo:
            raw_rms.append(0.0)
        else:
            seg = arr[lo:hi]
            raw_rms.append(float(np.sqrt(np.mean(seg * seg))))

    ref_rms = float(np.percentile(raw_rms, 95)) if raw_rms else 0.0
    ref_rms = max(ref_rms, 1.0e-5)

    frames: list[dict[str, Any]] = []
    prev_weights = [0.0] * len(FACS_CHANNELS)
    word_idx = 0

    for i in range(frame_count):
        t = i / fps
        energy = min(1.0, max(0.0, math.sqrt(raw_rms[i] / ref_rms)))
        if energy < 0.06:
            energy = 0.0

        while word_idx + 1 < len(words) and t > float(words[word_idx]["end"]):
            word_idx += 1

        active_word: dict[str, Any] | None = None
        if word_idx < len(words):
            w = words[word_idx]
            if float(w["start"]) - 0.03 <= t <= float(w["end"]) + 0.03:
                active_word = w

        weights = [0.0] * len(FACS_CHANNELS)
        if energy > 0.0:
            weights[FACS_INDEX["jawOpen"]] = 0.25 * energy
            weights[FACS_INDEX["browInnerUp"]] = min(0.22, 0.16 * energy)
            weights[FACS_INDEX["cheekSquintLeft"]] = min(0.20, 0.14 * energy)
            weights[FACS_INDEX["cheekSquintRight"]] = min(0.20, 0.14 * energy)
            if active_word is not None:
                letters = [ch for ch in str(active_word["word"]) if ch.isalpha()]
                if letters:
                    st = float(active_word["start"])
                    en = max(st + 1.0e-4, float(active_word["end"]))
                    prog = min(0.9999, max(0.0, (t - st) / (en - st)))
                    ch = letters[int(prog * len(letters))]
                    _apply_viseme_char(weights, ch, energy)
            else:
                weights[FACS_INDEX["jawOpen"]] = 0.45 * energy
                weights[FACS_INDEX["mouthLowerDownLeft"]] = 0.20 * energy
                weights[FACS_INDEX["mouthLowerDownRight"]] = 0.20 * energy

        # Temporal smoothing + strict [0, 1] clamp
        smoothed: list[float] = []
        for j, w_val in enumerate(weights):
            blend = 0.65 * w_val + 0.35 * prev_weights[j]
            if not math.isfinite(blend):
                blend = 0.0
            blend = min(1.0, max(0.0, blend))
            smoothed.append(round(blend, 5))
        prev_weights = smoothed

        frames.append({"time": round(t, 4), "weights": smoothed})

    return frames, round(duration_s, 4)


def process_single(
    *,
    ffmpeg_bin: str,
    whisper: WhisperModel,
    pipeline: KPipeline | None,
    voice_pt: Path | None,
    voice_name: str,
    text: str | None,
    input_audio: Path | None,
    output_wav: Path | None,
    output_json: Path | None,
    target_lufs: float,
    fps: float,
) -> dict[str, Any]:
    _ensure_audio_deps()
    with tempfile.TemporaryDirectory(prefix="aether_vo_") as tmp_dir:
        tmp = Path(tmp_dir)
        raw_wav = tmp / "raw.wav"
        norm_wav = output_wav if output_wav is not None else (tmp / "norm.wav")

        if text is not None:
            assert pipeline is not None and voice_pt is not None
            audio, sr = synthesize_kokoro(pipeline, text, voice_pt)
            sf.write(str(raw_wav), audio, sr, subtype="PCM_16")
        elif input_audio is not None:
            load_and_validate_input_audio(ffmpeg_bin, input_audio, raw_wav)
        else:
            raise ValueError("Either text or input_audio must be provided")

        integrated_lufs, is_silence = normalize_audio_lufs(
            ffmpeg_bin=ffmpeg_bin,
            raw_wav=raw_wav,
            out_wav=norm_wav,
            target_lufs=target_lufs,
        )

        info = sf.info(str(norm_wav))
        duration_s = float(info.duration) if info.duration else 0.0

        words = transcribe_words(
            whisper=whisper,
            wav_path=norm_wav,
            duration_s=duration_s,
            source_text=text,
            is_silence=is_silence,
        )

        facs_frames, measured_dur = generate_facs_frames(
            wav_path=norm_wav,
            words=words,
            fps=fps,
            is_silence=is_silence,
        )

        payload: dict[str, Any] = {
            "voice": voice_name,
            "target_lufs": float(target_lufs),
            "integrated_lufs": float(integrated_lufs),
            "duration_s": float(measured_dur),
            "fps": float(fps),
            "channel_names": list(FACS_CHANNELS),
            "words": words,
            "facs_frames": facs_frames,
        }

        if output_json is not None:
            output_json.parent.mkdir(parents=True, exist_ok=True)
            output_json.write_text(json.dumps(payload, indent=2), encoding="utf-8")

        return payload


def _collect_ink_spoken_text(node: Any, in_eval: bool = False) -> list[str]:
    lines: list[str] = []
    if isinstance(node, list):
        eval_depth = 0
        for item in node:
            if item == "ev":
                eval_depth += 1
                continue
            if item == "/ev":
                eval_depth = max(0, eval_depth - 1)
                continue
            active_eval = in_eval or (eval_depth > 0)
            if isinstance(item, str):
                if not active_eval and item.startswith("^"):
                    txt = item[1:].strip()
                    if txt:
                        lines.append(txt)
            elif isinstance(item, (list, dict)):
                lines.extend(_collect_ink_spoken_text(item, in_eval=active_eval))
    elif isinstance(node, dict):
        for k, v in node.items():
            if k in ("#f", "#n", "VAR=", "VAR?", "listDefs", "global decl"):
                continue
            lines.extend(_collect_ink_spoken_text(v, in_eval=in_eval))
    return lines


def extract_ink_knots(ink_path: Path) -> list[tuple[str, str]]:
    doc = json.loads(ink_path.read_text(encoding="utf-8-sig"))
    if not isinstance(doc, dict) or not isinstance(doc.get("root"), list):
        raise ValueError(f"Invalid .ink.json structure in '{ink_path}'")

    knots: list[tuple[str, str]] = []
    root = doc["root"]
    containers: list[dict[str, Any]] = [item for item in root if isinstance(item, dict)]
    for container in containers:
        for knot_name, knot_body in container.items():
            if knot_name in ("global decl",) or str(knot_name).startswith("#"):
                continue
            fragments = _collect_ink_spoken_text(knot_body, in_eval=False)
            spoken = " ".join(fragments).strip()
            if spoken:
                knots.append((str(knot_name), spoken))

    if not knots:
        # Fallback: extract root-level spoken lines as a single "root" knot
        root_spoken = " ".join(_collect_ink_spoken_text(root, in_eval=False)).strip()
        if root_spoken:
            knots.append(("root", root_spoken))

    return knots


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Aether Engine local Kokoro-82M + faster-whisper + 52-FACS worker")
    parser.add_argument("--text", type=str, default=None, help="Dialogue line to synthesize")
    parser.add_argument("--ink", type=Path, default=None, help="Compiled .ink.json file for batch knot synthesis")
    parser.add_argument("--output-dir", type=Path, default=None, help="Output directory for --ink batch mode")
    parser.add_argument("--input-audio", type=Path, default=None, help="Existing audio file to normalize and analyze")
    parser.add_argument("--output-wav", type=Path, default=None, help="Output normalized PCM16 WAV path")
    parser.add_argument("--output-json", type=Path, default=None, help="Output VO/FACS JSON path")
    parser.add_argument("--target-lufs", type=float, default=-20.0, help="Target integrated LUFS (default: -20.0)")
    parser.add_argument("--voice", type=str, default=DEFAULT_VOICE, help="Kokoro voice preset (default: af_heart)")
    parser.add_argument("--fps", type=float, default=30.0, help="FACS curve sample rate in FPS (default: 30.0)")

    args = parser.parse_args(argv)

    modes = sum(x is not None for x in (args.text, args.ink, args.input_audio))
    if modes != 1:
        print("error: specify exactly one of --text, --ink, or --input-audio", file=sys.stderr)
        return 2

    if not math.isfinite(args.fps) or args.fps <= 0.0:
        print(f"error: --fps must be finite and > 0, got {args.fps}", file=sys.stderr)
        return 2

    if not math.isfinite(args.target_lufs) or args.target_lufs > 0.0 or args.target_lufs < -70.0:
        print(f"error: --target-lufs must be in [-70.0, 0.0], got {args.target_lufs}", file=sys.stderr)
        return 2

    # T2_P10_01: Reject empty/whitespace --text BEFORE creating any output files
    if args.text is not None and not args.text.strip():
        print("error: --text must not be empty or whitespace-only", file=sys.stderr)
        return 1

    if args.ink is not None:
        if args.output_dir is None:
            print("error: --output-dir is required when using --ink", file=sys.stderr)
            return 2
        if not args.ink.is_file():
            print(f"error: .ink.json file not found: '{args.ink}'", file=sys.stderr)
            return 1

    try:
        ffmpeg_bin = find_ffmpeg()
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    # Validate --input-audio early before loading Whisper if corrupt
    if args.input_audio is not None:
        try:
            with tempfile.TemporaryDirectory(prefix="aether_vo_chk_") as chk_dir:
                load_and_validate_input_audio(ffmpeg_bin, args.input_audio, Path(chk_dir) / "probe.wav")
        except Exception as exc:
            print(f"error: invalid audio input '{args.input_audio}': {exc}", file=sys.stderr)
            return 1

    need_tts = (args.text is not None) or (args.ink is not None)
    try:
        pipeline, kokoro_snap, whisper = load_models(need_tts=need_tts)
    except Exception as exc:
        print(f"error: failed to load offline AI models: {exc}", file=sys.stderr)
        return 1

    voice_pt: Path | None = None
    voice_name = args.voice
    if need_tts:
        assert kokoro_snap is not None
        try:
            voice_pt, voice_name = resolve_voice_path(kokoro_snap, args.voice)
        except Exception as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1

    if args.ink is not None:
        try:
            knots = extract_ink_knots(args.ink)
            if not knots:
                print(f"error: no spoken dialogue knots found in '{args.ink}'", file=sys.stderr)
                return 1
            args.output_dir.mkdir(parents=True, exist_ok=True)
            manifest: list[dict[str, Any]] = []
            used_names_lower: set[str] = set()
            for idx, (knot_name, spoken) in enumerate(knots):
                safe = re.sub(r"[^A-Za-z0-9_.-]+", "_", knot_name).strip("_") or f"knot_{idx}"
                candidate = safe
                if candidate.lower() in used_names_lower:
                    candidate = f"{safe}_{idx}"
                    suffix_n = 1
                    while candidate.lower() in used_names_lower:
                        candidate = f"{safe}_{idx}_{suffix_n}"
                        suffix_n += 1
                used_names_lower.add(candidate.lower())
                out_wav = args.output_dir / f"{candidate}.wav"
                out_json = args.output_dir / f"{candidate}.json"
                res = process_single(
                    ffmpeg_bin=ffmpeg_bin,
                    whisper=whisper,
                    pipeline=pipeline,
                    voice_pt=voice_pt,
                    voice_name=voice_name,
                    text=spoken,
                    input_audio=None,
                    output_wav=out_wav,
                    output_json=out_json,
                    target_lufs=args.target_lufs,
                    fps=args.fps,
                )
                manifest.append(
                    {
                        "knot": knot_name,
                        "wav": str(out_wav),
                        "json": str(out_json),
                        "integrated_lufs": res["integrated_lufs"],
                        "duration_s": res["duration_s"],
                        "words": len(res["words"]),
                        "facs_frames": len(res["facs_frames"]),
                    }
                )
            print(json.dumps({"ok": True, "knots": manifest}))
            return 0
        except Exception as exc:
            print(f"error: batch ink VO generation failed: {exc}", file=sys.stderr)
            return 1

    try:
        payload = process_single(
            ffmpeg_bin=ffmpeg_bin,
            whisper=whisper,
            pipeline=pipeline,
            voice_pt=voice_pt,
            voice_name=voice_name,
            text=args.text,
            input_audio=args.input_audio,
            output_wav=args.output_wav,
            output_json=args.output_json,
            target_lufs=args.target_lufs,
            fps=args.fps,
        )
        if args.output_json is None:
            print(json.dumps(payload, indent=2))
        else:
            print(
                json.dumps(
                    {
                        "ok": True,
                        "integrated_lufs": payload["integrated_lufs"],
                        "duration_s": payload["duration_s"],
                        "words": len(payload["words"]),
                        "facs_frames": len(payload["facs_frames"]),
                    }
                )
            )
        return 0
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
