"""AetherEngine opaque-box E2E test runner and CLI."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path
from typing import Sequence

E2E_ROOT = Path(__file__).resolve().parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from lib.env import discover_binaries, find_engine_root, probe_capabilities  # noqa: E402
from lib.registry import (  # noqa: E402
    ALL_SUITES,
    ALL_TIERS,
    RunMode,
    SuiteMode,
    TestResult,
    discover_tests,
    normalize_features,
    parse_suite,
    parse_tiers,
    run_tests,
)


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="run_e2e.py",
        description="AetherEngine Opaque-Box E2E Test Suite Runner",
    )
    parser.add_argument(
        "--tier",
        default="all",
        help="Tier filter: 1, 2, 3, 4, comma-separated, or 'all' (default: all)",
    )
    parser.add_argument(
        "--feature",
        action="append",
        default=None,
        help="Feature filter F1..F23 and/or P01..P17 (repeatable and/or comma-separated)",
    )
    parser.add_argument(
        "--suite",
        choices=ALL_SUITES,
        default="all",
        help="Suite filter: all, legacy (F1..F23), or pipeline (P01..P17) (default: all)",
    )
    parser.add_argument(
        "--mode",
        choices=("progressive", "strict"),
        default="progressive",
        help="progressive skips unimplemented capabilities as SKIP_PENDING_IMPL; strict fails on any skip",
    )
    parser.add_argument(
        "--self-check",
        action="store_true",
        help="Run harness self-check suite (tests/e2e/test_selfcheck.py)",
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="List discovered tests matching --tier and --feature filters and exit 0",
    )
    parser.add_argument(
        "--report-json",
        default=None,
        help="Write structured JSON test report to this path",
    )
    parser.add_argument(
        "--host-url",
        default=None,
        help="Optional external aether-host URL for explicit inspection",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=30.0,
        help="Default per-test/subprocess timeout in seconds (default: 30.0)",
    )
    parser.add_argument(
        "--tests-root",
        default=None,
        help="Optional directory containing tier1/..tier4/ test modules (default: tests/e2e)",
    )
    parser.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="Verbose per-test output",
    )
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(list(argv) if argv is not None else None)

    if args.self_check:
        import test_selfcheck

        return test_selfcheck.run_selfcheck(verbose=args.verbose)

    try:
        tiers = parse_tiers(args.tier)
        features = normalize_features(args.feature) if args.feature else ()
        suite: SuiteMode = parse_suite(args.suite)
    except ValueError as exc:
        print(f"Argument error: {exc}", file=sys.stderr)
        return 2

    tests_root = Path(args.tests_root).resolve() if args.tests_root else E2E_ROOT
    if args.tests_root and not tests_root.is_dir():
        print(f"Argument error: --tests-root directory does not exist: {tests_root}", file=sys.stderr)
        return 2

    tests = discover_tests(tests_root, tiers=tiers, features=features, suite=suite, reset_registry=True)

    if args.list:
        print(
            f"Discovered {len(tests)} E2E test(s) "
            f"[suite={suite} tiers={','.join(str(t) for t in tiers)} features={','.join(features) or 'ALL'}]:"
        )
        for tc in tests:
            feats = ",".join(tc.features)
            ms = tc.milestone or "-"
            print(f"  {tc.id} | T{tc.tier} | {feats} | {ms} | {tc.title}")
        return 0

    engine_root = find_engine_root(E2E_ROOT)
    binaries = discover_binaries(engine_root)
    caps = probe_capabilities(binaries) if tests else None
    mode: RunMode = args.mode

    def _on_result(res: TestResult) -> None:
        if args.verbose or res.status in ("FAIL", "ERROR") or (mode == "strict" and res.status == "SKIP_PENDING_IMPL"):
            feats = ",".join(res.features)
            detail = f" — {res.message}" if res.message else ""
            print(f"[{res.status}] {res.id} (T{res.tier} {feats}, {res.duration_ms:.1f}ms): {res.title}{detail}")
            if res.traceback and (args.verbose or res.status in ("FAIL", "ERROR")):
                print(res.traceback.rstrip())

    summary = run_tests(
        tests,
        mode=mode,
        tiers=tiers if tiers else ALL_TIERS,
        features=features,
        suite=suite,
        engine_root=engine_root,
        e2e_root=tests_root,
        binaries=binaries,
        caps=caps,
        timeout=args.timeout,
        external_host_url=args.host_url,
        verbose=args.verbose,
        on_result=_on_result,
    )

    print(summary.format_summary())

    if args.report_json:
        report_path = Path(args.report_json)
        report_path.parent.mkdir(parents=True, exist_ok=True)
        report_path.write_text(summary.to_json(indent=2), encoding="utf-8")
        if args.verbose:
            print(f"Wrote JSON report to {report_path}")

    return summary.exit_code


if __name__ == "__main__":
    raise SystemExit(main())
