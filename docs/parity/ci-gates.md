# CI gates (gap/ci-gates)

Branch `gap/ci-gates`. Workflow `.github/workflows/ci-gates.yml`, scripts `scripts/ci/*.mjs` and `scripts/bench-gate.mjs`, doc [docs/pipeline/CI_GATES.md](../pipeline/CI_GATES.md).

| id | status | evidence |
|---|---|---|
| ci.asset_gate | real | `scripts/ci/asset-gate.mjs`; sample `samples/gate_sample` validates clean, cooks (3 assets), `package --target server --smoke` boots; negative self-test on `tests/fixtures/validate_project` expects exit 1 and the 16 codes of its `expected_report.json`. Run locally: exit 0, and exit 1 when a bad OBJ is added to the sample |
| ci.visual_gate | real, goldens pending | `visual_gate.rs` gains `pending`, `hint`, `pending_but_golden_exists`; tests `missing_golden_failure_carries_bless_instructions`, `pending_case_without_golden_is_reported_but_does_not_fail`, `pending_flag_cannot_outlive_the_golden`, `committed_pending_flags_match_committed_goldens`. Software-profile render ran locally (dx12, render path ok, golden pending). Real-GPU job is optional (`vars.AETHER_GPU_RUNNER`). No golden is blessed: the owner does that on the GPU |
| ci.perf_gate | real | `scripts/bench-gate.mjs`: table, `evidence/ci/bench.json`, `--tighten` self-test, cook and validate metrics, 10x ceilings for other machines |
| ci.full_tests | written, not run on hosted runners | `ci-gates.yml` jobs `clippy` and `tests` on windows-latest and ubuntu-latest with cache, Linux packages, timeouts, flaky-test retry |
| ci.agent_summaries | real | `scripts/ci/lib.mjs`, schema `aether.ci.gate.v1`, `evidence/ci/<gate>.json`, uploaded per job |

## Measured here (Windows, 16 threads, release binaries, machine label `dev-workstation-rtx-5060-ti`)

Reproduce: `node scripts/bench-gate.mjs --deterministic-only --update` (merges into `bench/baseline/cpu-baseline.json`).

| metric | baseline | note |
|---|---|---|
| `cook.cold_mb_per_s` | 100.9 | `aether-cook synth --mb 40 --seed 1`, cold, no cache, best of 2 |
| `cook.one_asset_recook_ms` | 386.4 | cache filled, one OBJ edited, process wall time |
| `cook.warm_assets_cooked` / `cook.recook_assets_cooked` / `cook.assets` | 0 / 1 / 20 | deterministic |
| `validate.wall_ms` | 15.8 | `aether-asset validate tests/fixtures/validate_project --json`, best of runs, process wall time |
| `validate.diagnostics` | 16 | deterministic |

These timing baselines are machine-specific and were taken while other builds were running on the machine; re-baseline on an idle machine (see CI_GATES.md). On a loaded machine the 10% same-machine gate reports regressions of 20 to 180% on these metrics, which is why hosted CI only uses the deterministic metrics and the 10x ceilings.

## Not verifiable without a real CI run

Hosted-runner behaviour (WARP and lavapipe adapters opening in `visual-gate`, Linux package set, cache keys, timings on 2-4 core runners, the whole-workspace test and clippy run on both OSes, artifact upload). See the report for details.
