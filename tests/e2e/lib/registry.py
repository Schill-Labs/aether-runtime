"""Test registry, decorator, discovery, filtering, execution, and reporting."""

from __future__ import annotations

import importlib.util
import json
import sys
import time
import traceback
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any, Callable, Iterable, Literal, Sequence

from .env import BinaryPaths, Capabilities, IsolatedEnv, discover_binaries, find_engine_root, probe_capabilities

LEGACY_FEATURES: tuple[str, ...] = tuple(f"F{i}" for i in range(1, 24))
PIPELINE_FEATURES: tuple[str, ...] = tuple(f"P{i:02d}" for i in range(1, 18))
ALL_FEATURES: tuple[str, ...] = LEGACY_FEATURES + PIPELINE_FEATURES
ALL_TIERS: tuple[int, ...] = (1, 2, 3, 4)
ALL_SUITES: tuple[str, ...] = ("all", "legacy", "pipeline")

Status = Literal["PASS", "FAIL", "SKIP_PENDING_IMPL", "ERROR"]
RunMode = Literal["progressive", "strict"]
SuiteMode = Literal["all", "legacy", "pipeline"]


class SkipPendingImpl(Exception):
    """Raised when a test exercises a milestone capability not yet implemented."""


@dataclass
class E2EContext:
    """Execution context supplied to every registered E2E test function."""

    engine_root: Path
    e2e_root: Path
    binaries: BinaryPaths
    caps: Capabilities
    timeout: float = 30.0
    external_host_url: str | None = None
    verbose: bool = False
    mode: RunMode = "progressive"

    def new_isolated_env(self, prefix: str = "aether_e2e_") -> IsolatedEnv:
        return IsolatedEnv(prefix=prefix, binaries=self.binaries)


@dataclass(frozen=True)
class TestCase:
    """Metadata and callable for one registered E2E test."""

    id: str
    tier: int
    features: tuple[str, ...]
    title: str
    fn: Callable[[E2EContext], None]
    requires: tuple[str, ...] = ()
    milestone: str | None = None
    module: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "tier": self.tier,
            "features": list(self.features),
            "title": self.title,
            "requires": list(self.requires),
            "milestone": self.milestone,
            "module": self.module,
        }


@dataclass
class TestResult:
    """Execution result for a single E2E test."""

    id: str
    tier: int
    features: tuple[str, ...]
    title: str
    status: Status
    duration_ms: float
    message: str = ""
    traceback: str = ""
    milestone: str | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "tier": self.tier,
            "features": list(self.features),
            "title": self.title,
            "status": self.status,
            "duration_ms": round(self.duration_ms, 3),
            "message": self.message,
            "traceback": self.traceback,
            "milestone": self.milestone,
        }


@dataclass
class BucketStats:
    """Pass/fail/skip counts for a tier or feature bucket."""

    total: int = 0
    passed: int = 0
    failed: int = 0
    skipped_pending: int = 0
    errors: int = 0
    duration_ms: float = 0.0

    def record(self, status: Status, duration_ms: float) -> None:
        self.total += 1
        self.duration_ms += duration_ms
        if status == "PASS":
            self.passed += 1
        elif status == "FAIL":
            self.failed += 1
        elif status == "SKIP_PENDING_IMPL":
            self.skipped_pending += 1
        elif status == "ERROR":
            self.errors += 1

    def to_dict(self) -> dict[str, Any]:
        return {
            "total": self.total,
            "passed": self.passed,
            "failed": self.failed,
            "skipped_pending": self.skipped_pending,
            "errors": self.errors,
            "duration_ms": round(self.duration_ms, 3),
        }


@dataclass
class RunSummary:
    """Aggregated E2E execution report with tier and feature breakdowns."""

    mode: RunMode
    tiers: tuple[int, ...]
    features: tuple[str, ...]
    total: int
    passed: int
    failed: int
    skipped_pending: int
    errors: int
    duration_ms: float
    exit_code: int
    by_tier: dict[str, BucketStats] = field(default_factory=dict)
    by_feature: dict[str, BucketStats] = field(default_factory=dict)
    results: list[TestResult] = field(default_factory=list)
    capabilities: dict[str, Any] = field(default_factory=dict)
    suite: SuiteMode = "all"

    def to_dict(self) -> dict[str, Any]:
        return {
            "mode": self.mode,
            "suite": self.suite,
            "tiers": list(self.tiers),
            "features": list(self.features),
            "total": self.total,
            "passed": self.passed,
            "failed": self.failed,
            "skipped_pending": self.skipped_pending,
            "errors": self.errors,
            "duration_ms": round(self.duration_ms, 3),
            "exit_code": self.exit_code,
            "by_tier": {k: v.to_dict() for k, v in self.by_tier.items()},
            "by_feature": {k: v.to_dict() for k, v in self.by_feature.items()},
            "capabilities": self.capabilities,
            "results": [r.to_dict() for r in self.results],
        }

    def to_json(self, indent: int = 2) -> str:
        return json.dumps(self.to_dict(), indent=indent)

    def format_summary(self) -> str:
        lines: list[str] = []
        lines.append(
            f"Summary [mode={self.mode} suite={self.suite}]: total={self.total} "
            f"PASS={self.passed} FAIL={self.failed} "
            f"SKIP_PENDING_IMPL={self.skipped_pending} ERROR={self.errors} "
            f"duration={self.duration_ms:.1f}ms exit_code={self.exit_code}"
        )
        lines.append("")
        lines.append("By Tier:")
        lines.append("  Tier | Total | Pass | Fail | SkipPending | Error | Duration(ms)")
        lines.append("  -----+-------+------+------+-------------+-------+-------------")
        for tier in ALL_TIERS:
            b = self.by_tier.get(str(tier), BucketStats())
            lines.append(
                f"  T{tier:<3} | {b.total:5d} | {b.passed:4d} | {b.failed:4d} | "
                f"{b.skipped_pending:11d} | {b.errors:5d} | {b.duration_ms:11.1f}"
            )
        lines.append("")
        lines.append("By Feature:")
        lines.append("  Feat | Total | Pass | Fail | SkipPending | Error | Duration(ms)")
        lines.append("  -----+-------+------+------+-------------+-------+-------------")
        for feat in ALL_FEATURES:
            b = self.by_feature.get(feat, BucketStats())
            lines.append(
                f"  {feat:<4} | {b.total:5d} | {b.passed:4d} | {b.failed:4d} | "
                f"{b.skipped_pending:11d} | {b.errors:5d} | {b.duration_ms:11.1f}"
            )
        return "\n".join(lines)


def normalize_features(features: Sequence[str] | str) -> tuple[str, ...]:
    """Validate and normalize feature tags like ``'f1,P1,p09'`` into ``('F1', 'P01', 'P09')``."""
    raw_items: list[str] = []
    if isinstance(features, str):
        raw_items.extend(part.strip() for part in features.split(","))
    else:
        for item in features:
            raw_items.extend(part.strip() for part in str(item).split(","))
    normalized: list[str] = []
    seen: set[str] = set()
    for item in raw_items:
        if not item:
            continue
        upper = item.upper()
        if upper.startswith("P") and upper[1:].isdigit():
            num = int(upper[1:])
            if 1 <= num <= 17:
                upper = f"P{num:02d}"
        if upper not in ALL_FEATURES:
            raise ValueError(f"Unknown feature '{item}'; expected one of F1..F23 or P01..P17")
        if upper not in seen:
            seen.add(upper)
            normalized.append(upper)
    return tuple(normalized)


def parse_suite(suite_arg: str | None) -> SuiteMode:
    """Parse ``--suite`` argument (``all|legacy|pipeline``)."""
    if suite_arg is None:
        return "all"
    norm = str(suite_arg).strip().lower()
    if norm == "":
        return "all"
    if norm not in ALL_SUITES:
        raise ValueError(f"Invalid suite '{suite_arg}'; expected all, legacy, or pipeline")
    return norm  # type: ignore[return-value]


def suite_features(suite: SuiteMode) -> frozenset[str] | None:
    """Return allowed feature tags for ``suite``, or ``None`` for ``all``."""
    if suite == "legacy":
        return frozenset(LEGACY_FEATURES)
    if suite == "pipeline":
        return frozenset(PIPELINE_FEATURES)
    return None


def parse_tiers(tier_arg: str | int | None) -> tuple[int, ...]:
    """Parse ``--tier`` argument (``1|2|3|4|all``) into a tuple of tier integers."""
    if tier_arg is None:
        return ALL_TIERS
    raw = str(tier_arg).strip().lower()
    if raw in ("", "all"):
        return ALL_TIERS
    tiers: list[int] = []
    for part in raw.split(","):
        p = part.strip()
        if not p:
            continue
        val = int(p)
        if val not in ALL_TIERS:
            raise ValueError(f"Invalid tier '{p}'; expected 1, 2, 3, 4, or all")
        if val not in tiers:
            tiers.append(val)
    return tuple(sorted(tiers))


_REGISTRY: dict[str, TestCase] = {}


def clear_registry() -> None:
    """Clear all registered tests in the default global registry."""
    _REGISTRY.clear()


def register_test(tc: TestCase) -> TestCase:
    """Register a ``TestCase`` in the global registry, rejecting duplicate IDs."""
    if tc.id in _REGISTRY:
        existing = _REGISTRY[tc.id]
        if existing.fn is not tc.fn:
            raise ValueError(f"Duplicate test id '{tc.id}' ({existing.module} vs {tc.module})")
    _REGISTRY[tc.id] = tc
    return tc


def get_registered_tests() -> list[TestCase]:
    """Return all registered tests sorted deterministically by ``(tier, id)``."""
    return sorted(_REGISTRY.values(), key=lambda t: (t.tier, t.id))


def e2e_test(
    id: str,
    tier: int,
    features: Sequence[str] | str,
    title: str,
    requires: Sequence[str] = (),
    milestone: str | None = None,
) -> Callable[[Callable[[E2EContext], None]], Callable[[E2EContext], None]]:
    """Decorator registering an E2E test case with tier, features, and capability requirements."""
    if tier not in ALL_TIERS:
        raise ValueError(f"Invalid tier {tier!r} for test '{id}'; expected 1..4")
    norm_features = normalize_features(features)
    if not norm_features:
        raise ValueError(f"Test '{id}' must declare at least one feature in F1..F23 or P01..P17")
    req_tuple = tuple(str(r) for r in requires)

    def decorator(fn: Callable[[E2EContext], None]) -> Callable[[E2EContext], None]:
        tc = TestCase(
            id=id,
            tier=tier,
            features=norm_features,
            title=title,
            fn=fn,
            requires=req_tuple,
            milestone=milestone,
            module=getattr(fn, "__module__", ""),
        )
        register_test(tc)
        setattr(fn, "_e2e_test_case", tc)
        return fn

    return decorator


def filter_tests(
    tests: Iterable[TestCase],
    tiers: Sequence[int] | None = None,
    features: Sequence[str] | None = None,
    suite: SuiteMode = "all",
) -> list[TestCase]:
    """Filter test cases by tier, suite, and/or feature overlap."""
    tier_set = set(tiers) if tiers else set(ALL_TIERS)
    norm_suite = parse_suite(suite)
    s_feats = suite_features(norm_suite)
    feat_set = set(normalize_features(features)) if features else None
    if s_feats is not None and feat_set is not None:
        effective_feats: set[str] | None = feat_set.intersection(s_feats)
    elif s_feats is not None:
        effective_feats = set(s_feats)
    else:
        effective_feats = feat_set
    matched: list[TestCase] = []
    for tc in tests:
        if tc.tier not in tier_set:
            continue
        if effective_feats is not None and not effective_feats.intersection(tc.features):
            continue
        matched.append(tc)
    matched.sort(key=lambda t: (t.tier, t.id))
    return matched


def discover_tests(
    e2e_root: Path,
    tiers: Sequence[int] | None = None,
    features: Sequence[str] | None = None,
    *,
    suite: SuiteMode = "all",
    reset_registry: bool = False,
) -> list[TestCase]:
    """Import ``tier1/test_*.py`` .. ``tier4/test_*.py`` and return matching tests.

    Missing or empty ``tier*`` directories are skipped cleanly and return ``[]``.
    """
    if reset_registry:
        clear_registry()
        for mod_name in [k for k in sys.modules if k.startswith("e2e_discovered_")]:
            sys.modules.pop(mod_name, None)

    tier_list = tuple(tiers) if tiers else ALL_TIERS
    e2e_str = str(e2e_root.resolve())
    if e2e_str not in sys.path:
        sys.path.insert(0, e2e_str)

    for tier in tier_list:
        tier_dir = e2e_root / f"tier{tier}"
        if not tier_dir.is_dir():
            continue
        for py_file in sorted(tier_dir.glob("test_*.py")):
            mod_name = f"e2e_discovered_tier{tier}_{py_file.stem}"
            if mod_name in sys.modules:
                continue
            spec = importlib.util.spec_from_file_location(mod_name, py_file)
            if spec is None or spec.loader is None:
                continue
            module = importlib.util.module_from_spec(spec)
            sys.modules[mod_name] = module
            spec.loader.exec_module(module)

    return filter_tests(get_registered_tests(), tiers=tier_list, features=features, suite=suite)


def run_tests(
    tests: Sequence[TestCase],
    *,
    mode: RunMode = "progressive",
    tiers: Sequence[int] = ALL_TIERS,
    features: Sequence[str] = (),
    suite: SuiteMode = "all",
    engine_root: Path | None = None,
    e2e_root: Path | None = None,
    binaries: BinaryPaths | None = None,
    caps: Capabilities | None = None,
    timeout: float = 30.0,
    external_host_url: str | None = None,
    verbose: bool = False,
    on_result: Callable[[TestResult], None] | None = None,
) -> RunSummary:
    """Execute ``tests`` sequentially with capability gating and structured reporting."""
    resolved_engine = find_engine_root(engine_root)
    resolved_e2e = e2e_root.resolve() if e2e_root is not None else (resolved_engine / "tests" / "e2e")
    resolved_bins = binaries if binaries is not None else discover_binaries(resolved_engine)

    if caps is not None:
        resolved_caps = caps
    elif tests:
        resolved_caps = probe_capabilities(resolved_bins)
    else:
        resolved_caps = Capabilities()

    ctx = E2EContext(
        engine_root=resolved_engine,
        e2e_root=resolved_e2e,
        binaries=resolved_bins,
        caps=resolved_caps,
        timeout=timeout,
        external_host_url=external_host_url,
        verbose=verbose,
        mode=mode,
    )

    by_tier: dict[str, BucketStats] = {str(t): BucketStats() for t in ALL_TIERS}
    by_feature: dict[str, BucketStats] = {f: BucketStats() for f in ALL_FEATURES}
    results: list[TestResult] = []

    run_t0 = time.perf_counter()
    passed = 0
    failed = 0
    skipped_pending = 0
    errors = 0

    for tc in tests:
        t0 = time.perf_counter()
        missing = resolved_caps.missing(tc.requires) if tc.requires else []
        status: Status
        message = ""
        tb_text = ""

        if missing:
            status = "SKIP_PENDING_IMPL"
            message = f"missing capability: {', '.join(missing)}"
        else:
            try:
                tc.fn(ctx)
                status = "PASS"
            except SkipPendingImpl as exc:
                status = "SKIP_PENDING_IMPL"
                message = str(exc) or "pending milestone implementation"
            except AssertionError as exc:
                status = "FAIL"
                message = str(exc) or "assertion failed"
                tb_text = traceback.format_exc()
            except Exception as exc:
                status = "ERROR"
                message = f"{type(exc).__name__}: {exc}"
                tb_text = traceback.format_exc()

        dur_ms = (time.perf_counter() - t0) * 1000.0
        res = TestResult(
            id=tc.id,
            tier=tc.tier,
            features=tc.features,
            title=tc.title,
            status=status,
            duration_ms=dur_ms,
            message=message,
            traceback=tb_text,
            milestone=tc.milestone,
        )
        results.append(res)

        if status == "PASS":
            passed += 1
        elif status == "FAIL":
            failed += 1
        elif status == "SKIP_PENDING_IMPL":
            skipped_pending += 1
        elif status == "ERROR":
            errors += 1

        by_tier.setdefault(str(tc.tier), BucketStats()).record(status, dur_ms)
        for feat in tc.features:
            by_feature.setdefault(feat, BucketStats()).record(status, dur_ms)

        if on_result is not None:
            on_result(res)

    total_ms = (time.perf_counter() - run_t0) * 1000.0
    if failed > 0 or errors > 0 or (mode == "strict" and skipped_pending > 0):
        exit_code = 1
    else:
        exit_code = 0

    return RunSummary(
        mode=mode,
        suite=parse_suite(suite),
        tiers=tuple(tiers),
        features=tuple(features),
        total=len(results),
        passed=passed,
        failed=failed,
        skipped_pending=skipped_pending,
        errors=errors,
        duration_ms=total_ms,
        exit_code=exit_code,
        by_tier=by_tier,
        by_feature=by_feature,
        results=results,
        capabilities=resolved_caps.to_dict(),
    )
