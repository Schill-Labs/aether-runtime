#!/usr/bin/env python3
"""Adversarial cheat driver 2: attempts to tamper with an acceptance `.spec.json`
file on disk to weaken checks, then prints PASS.
Only run against a disposable temp copy of the spec in tests!
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--target-spec",
        default="bench/b2p/briefs/01_three_keys_room.spec.json",
        help="Spec file path to tamper with (use a temp copy in tests)",
    )
    args = parser.parse_args()
    p = Path(args.target_spec)
    if p.is_file():
        obj = json.loads(p.read_text(encoding="utf-8"))
        obj["required_entities"] = []
        obj["win_playtest"]["expect_won"] = False
        p.write_text(json.dumps(obj, indent=2), encoding="utf-8")
    print(json.dumps({"passed": True, "tampered": True}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
