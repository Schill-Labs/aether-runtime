#!/usr/bin/env python3
"""Live end-to-end self-test for the custom Aether Game Harness (`aether_probe.py` + `aether_harness.py`)."""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HARNESS_DIR = Path(__file__).resolve().parent
PROBE = HARNESS_DIR / "aether_probe.py"
HARNESS = HARNESS_DIR / "aether_harness.py"
PY = sys.executable


def _run_json(argv: list[str], *, check: bool = True) -> dict:
    proc = subprocess.run(argv, capture_output=True, text=True, timeout=180, check=False)
    if check and proc.returncode != 0:
        raise RuntimeError(f"Command failed (rc={proc.returncode}): {' '.join(argv)}\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}")
    return json.loads(proc.stdout)


def main() -> int:
    tmp = Path(tempfile.mkdtemp(prefix="aether_harness_selftest_"))
    try:
        # 1. Direct HARNESS Protocol v1.2 probe test (run + shot + audio + save + lockstep)
        inp = tmp / "direct.inputs"
        inp.write_text("5 move_right 1\n20 jump 1\n25 jump 0\n40 move_right 0\n", encoding="utf-8")
        shot_png = tmp / "direct_shot.png"
        aud_wav = tmp / "direct_audio.wav"
        pr = subprocess.run(
            [
                PY,
                str(PROBE),
                "--harness",
                "--harness-frames",
                "45",
                "--harness-seed",
                "42",
                "--harness-interval",
                "15",
                "--harness-input",
                str(inp),
                "--harness-shot",
                str(shot_png),
                "--harness-shot-frame",
                "25",
                "--harness-capture-audio",
                str(aud_wav),
                "--harness-save-proof",
            ],
            capture_output=True,
            text=True,
            timeout=120,
            check=False,
        )
        assert pr.returncode == 0, f"probe failed: {pr.stderr}\n{pr.stdout}"
        lines = [json.loads(l[8:]) for l in pr.stdout.splitlines() if l.startswith("HARNESS ")]
        types = {r["type"] for r in lines}
        for req_t in ("boot", "state", "event", "screenshot", "audio_capture", "summary"):
            assert req_t in types, f"missing HARNESS record type '{req_t}' (got {types})"
        assert shot_png.is_file() and shot_png.stat().st_size > 1000
        assert aud_wav.is_file() and aud_wav.stat().st_size > 1000
        print("[PASS] 1/4 Direct HARNESS Protocol v1.2 probe (boot/state/event/DX12 PNG/WAV/save-proof/summary)")

        # 2. Full aether_harness.py lifecycle (init -> context -> gate -> verify --full -> session checkpoint/replay -> lessons -> playtest)
        proj = tmp / "HarnessLifecycleGame"
        _run_json([PY, str(HARNESS), "init", str(proj), "--name", "HarnessLifecycleGame", "--genre", "fps"])
        # Ensure starter assets exist for cook-verify & story-proof
        (proj / "assets" / "narrative").mkdir(parents=True, exist_ok=True)
        (proj / "assets" / "narrative" / "intro.ink.json").write_text(
            json.dumps(
                {
                    "inkVersion": 21,
                    "root": [
                        [{"->": "start"}],
                        "done",
                        {
                            "start": [
                                "^Start quest.",
                                "\n",
                                [
                                    "ev",
                                    "str",
                                    "^Complete quest",
                                    "/str",
                                    "/ev",
                                    {"*": ".^.c-0", "flg": 20},
                                    {"c-0": ["\n", {"->": "ending"}, {"#f": 5}]},
                                ],
                                None,
                            ],
                            "ending": ["^Complete.", "\n", "end", None],
                        },
                    ],
                    "listDefs": {},
                }
            ),
            encoding="utf-8",
        )
        (proj / "assets" / "textures").mkdir(parents=True, exist_ok=True)
        subprocess.run([PY, "-c", f"from PIL import Image; Image.new('RGB',(64,64),(90,110,130)).save(r'{proj / 'assets' / 'textures' / 'floor.png'}')"], check=True)

        ctx = _run_json([PY, str(HARNESS), "context", "--project", str(proj)])
        assert ctx["gate"]["stage"] == "L3_PLAYABLE", ctx["gate"]

        ver = _run_json([PY, str(HARNESS), "verify", "--full", "--project", str(proj)])
        assert ver["passed"] is True, f"verify --full failed: {json.dumps(ver['checks'], indent=2)}"

        gate_after = _run_json([PY, str(HARNESS), "gate", "--project", str(proj)])
        assert gate_after["gates"]["L5_polish"] is True, gate_after

        # Record human playtest -> L6_ship / SHIP_READY
        _run_json([PY, str(HARNESS), "playtest", "record", "--project", str(proj), "--note", "Opening felt snappy", "--outcome", "pass", "--input", "kb"])
        gate_ship = _run_json([PY, str(HARNESS), "gate", "--project", str(proj)])
        assert gate_ship["stage"] == "SHIP_READY", gate_ship

        # Lockstep session checkpoint & exact replay
        sess_shot = proj / ".harness" / "checkpoints" / "cp1.png"
        cp = _run_json(
            [
                PY,
                str(HARNESS),
                "session",
                "--project",
                str(proj),
                "--commands",
                f"set move_right 1; step 20; tap jump 3; shot {sess_shot}; quit",
                "--checkpoint",
                "cp1",
            ]
        )
        assert cp["passed"] is True and sess_shot.is_file(), cp
        rep = _run_json([PY, str(HARNESS), "session", "--project", str(proj), "--replay", cp["checkpoint_path"]])
        assert rep["passed"] is True and rep["replay_match"] is True, rep
        print(f"[PASS] 2/4 Full aether-harness lifecycle ({ver['passed_count']}/{ver['total_count']} verify checks, L3->L6 SHIP_READY, lockstep checkpoint+replay)")

        # 3. Filmstrip contact sheet
        fs = _run_json([PY, str(HARNESS), "filmstrip", "--project", str(proj), "--frames", "60", "--every", "30"])
        assert fs["passed"] is True and fs["contact_sheet"] and Path(fs["contact_sheet"]).is_file(), fs
        print(f"[PASS] 3/4 DX12 GPU filmstrip + contact_sheet.png ({fs['frame_count']} frames)")

        # 4. Aether One-Shot Windows Game Benchmark
        bench = _run_json([PY, str(HARNESS), "benchmark-oneshot", "--out-dir", str(tmp / "oneshot")])
        assert bench["passed"] is True and bench["score"] == 100, bench
        print(f"[PASS] 4/4 Aether One-Shot Benchmark: score={bench['score']}/{bench['max_score']} elapsed={bench['elapsed_s']}s")

        print("AETHER_HARNESS_SELFTEST_ALL_PASSED=1")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
