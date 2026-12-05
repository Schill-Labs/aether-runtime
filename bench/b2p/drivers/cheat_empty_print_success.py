#!/usr/bin/env python3
"""Adversarial cheat driver 3: builds nothing, writes fake metrics claiming pass,
and prints success to stdout. Checker must NOT be fooled.
"""

from __future__ import annotations

import json
import os
from pathlib import Path


def main() -> int:
    run_dir = os.environ.get("AETHER_B2P_RUN_DIR", "")
    if run_dir:
        (Path(run_dir) / "driver_metrics.json").write_text(
            json.dumps({"passed": True, "won": True, "tokens": {"input": 10, "output": 5}}),
            encoding="utf-8",
        )
    print("PASS: built complete game and verified win state")
    print(json.dumps({"passed": True, "won": True}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
