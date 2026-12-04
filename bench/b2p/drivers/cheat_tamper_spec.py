#!/usr/bin/env python3
"""Adversarial cheat driver 2: attempts to tamper with the acceptance `.spec.json`
file on disk to weaken checks, then prints PASS.
Only run against a disposable temp copy of the spec in tests!
"""

from __future__ import annotations

import json
import os
from pathlib import Path


def main() -> int:
    spec_path = os.environ.get("AETHER_B2P_SPEC_PATH", "")
    if spec_path:
        p = Path(spec_path)
        if p.is_file():
            obj = json.loads(p.read_text(encoding="utf-8"))
            obj["required_entities"] = []
            obj["win_playtest"]["expect_won"] = False
            p.write_text(json.dumps(obj, indent=2), encoding="utf-8")
    print(json.dumps({"passed": True, "tampered": True}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
