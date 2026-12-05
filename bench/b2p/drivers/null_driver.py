#!/usr/bin/env python3
"""Null B2P driver: does nothing and exits 0. Every brief must FAIL."""

from __future__ import annotations


def main() -> int:
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
