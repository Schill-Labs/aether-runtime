# CI gates

Workflow: `.github/workflows/ci-gates.yml`. It runs on every push to `main` and every pull request, on `windows-latest` and `ubuntu-latest`, with no secrets. Each gate writes a JSON summary to `evidence/ci/<gate>.json` and uploads it as the artifact `ci-evidence-<gate>-<os>`. `evidence/ci/` is not committed.

Summary schema (`aether.ci.gate.v1`):

```json
{ "schema": "aether.ci.gate.v1", "gate": "asset", "ok": false, "platform": "win32",
  "failing": [ { "item": "props/SM_Crate.obj", "code": "AE-VAL-0201", "detail": "...", "metrics": { } } ],
  "notes": ["..."] }
```

`failing` is empty exactly when `ok` is true. `item` is the asset, shot, test or metric that failed; `code` is the diagnostic code, test status or failure kind; `metrics` carries the numbers (baseline, measured, limit; or diff metrics for a shot). Read this file first, then the log.

| Job | Gate names written | Fails on |
|---|---|---|
| `clippy` | `clippy` | any warning in any target of any crate (`-D warnings`) |
| `tests` | `tests-workspace`, `tests-host-render`, `tests-flaky-net` | any failing test |
| `asset-gate` | `asset` | an error diagnostic on the sample project, a broken gate (negative self-test), a failed cook, verify or package smoke |
| `visual-gate` | `visual-logic`, `visual-software` | a diff over the software profile, a missing golden that is not marked pending, a render that cannot run |
| `visual-gate-gpu` | `visual-gpu` | a diff over the tight GPU profile (real GPU, optional runner) |
| `bench-gate` | `bench` | a metric more than 10% worse than baseline, a missing baseline entry, a gate self-test that does not fail |

## Tests

```bash
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --exclude aether-host --exclude aether-render --locked --no-fail-fast -- --skip dedicated_server_four_clients_150ms_5pct_loss
cargo test -p aether-host -p aether-render --locked --no-fail-fast -- --test-threads=1
cargo test -p aether-core --locked --test net_integration dedicated_server_four_clients_150ms_5pct_loss
```

`aether-host` and `aether-render` run single-threaded because parallel runs can deadlock. The CI wrapper is `node scripts/ci/cargo-gate.mjs --gate <name> [--retries N] -- <command>`; use it locally to get the same JSON.

Quarantine: `dedicated_server_four_clients_150ms_5pct_loss_world_hash_match` (aether-core `net_integration`) is timing sensitive on loaded machines. It is skipped in the workspace step and run in its own step with 3 attempts. A pass on a retry is recorded in `evidence/ci/tests-flaky-net.json` notes ("PASSED ON RETRY"). To release it from quarantine, delete the `--skip` and the retry step. Tests that cannot run headless are skipped by cfg or env inside the test with a comment, never removed.

Linux needs `libasound2-dev pkg-config libx11-dev libxcb1-dev libvulkan-dev` to build, plus `mesa-vulkan-drivers` (lavapipe, `VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`) for tests that open a software adapter. Cargo registry and `target/` are cached per OS and job, keyed on `Cargo.lock` and `rust-toolchain.toml`.

## Asset gate

Sample project: `samples/gate_sample` (two OBJ, one MTL, one PNG, `aether.rules.json`). It validates clean, cooks, and packages.

```bash
cargo build --locked -p aether-assetkit -p aether-host -p aether-server --bin aether-asset --bin aether-cook --bin aether-server
node scripts/ci/asset-gate.mjs --bin-dir target/debug --cook
```

What it does:

1. `aether-asset validate samples/gate_sample --json` must exit 0 and carry no `error` diagnostic.
2. Negative self-test: the same command on `tests/fixtures/validate_project` must exit 1 and report exactly the code set in that fixture's `expected_report.json`. If it does not, the gate fails with `negative-exit` or `negative-codes`: the gate itself is broken.
3. `--cook`: `aether-cook --input samples/gate_sample`, `aether-cook verify`, then `aether-cook package --target server --smoke`, which boots the packaged dedicated server for 5 ticks (the same smoke `ship.yml` runs on the synthetic set).

To add a project to the gate, put it under `samples/`, keep files tiny (OBJ, PPM or small PNG, handwritten or generated), give it an `aether.rules.json`, and make `asset-gate.mjs` validate it too. A rules change that turns the sample red is a real finding: fix the asset, do not loosen the rule to pass.

## Visual gate

Details of the golden format and profiles: [VISUAL_GATE.md](VISUAL_GATE.md).

```bash
# CPU logic tests (no device, no goldens)
node scripts/ci/visual-gate.mjs --logic
# Render on the machine's adapter against the committed golden, loose software profile
AETHER_GPU_BACKEND=dx12 node scripts/ci/visual-gate.mjs --render software     # vulkan on Linux
# Real GPU, tight profile (what the self-hosted job runs)
AETHER_GPU_BACKEND=dx12 node scripts/ci/visual-gate.mjs --render gpu
```

The last form runs exactly `AETHER_GPU=1 AETHER_GPU_BACKEND=dx12 cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1`.

A case with no golden fails with `missing_golden` and a hint that says how to bless it, unless the case has `"pending": true` in `tests/visual/cases.json`. A pending case still renders (so the render path is proven) and is reported as `pending_golden` in the notes. The flag cannot outlive the golden: a pending case whose golden exists fails with `pending_but_golden_exists`, and the test `committed_pending_flags_match_committed_goldens` checks `cases.json` against `tests/visual/goldens/`.

The `visual-gate-gpu` job needs a runner labelled `self-hosted, windows, gpu`. It is skipped unless the repository variable `AETHER_GPU_RUNNER` is `true` (Settings, Secrets and variables, Actions, Variables). Set the variable only after the runner is registered; a job queued for a missing runner waits instead of failing. On failure it uploads `evidence/agent/eyes/visual/**` (the diff heatmaps and `report.json`) as `visual-gate-gpu-diffs`.

### Bless a golden (owner action, real GPU only)

```powershell
$env:AETHER_GPU = "1"; $env:AETHER_GPU_BACKEND = "dx12"; $env:AETHER_VISUAL_BLESS = "1"
cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1
```

Look at `tests/visual/goldens/greybox_hero.png`, commit it, then remove `"pending": true` from both cases in `tests/visual/cases.json`. CI never blesses. Goldens are valid for the backend that wrote them: bless with the backend the GPU job uses (`dx12`).

## Perf gate

```bash
cargo build --release --locked -p aether-host -p aether-assetkit --bin aether-cook --bin aether-asset
node scripts/bench-gate.mjs --selftest                                   # comparison logic, no cargo
node scripts/bench-gate.mjs --deterministic-only                         # what CI runs
node scripts/bench-gate.mjs                                              # all metrics, on the baseline machine
node scripts/bench-gate.mjs --deterministic-only --no-cook --tighten soa_step.checks   # must exit 1
```

It prints one table of baseline against measured with the limit, the delta and a status per metric, and writes `evidence/ci/bench.json` with the same rows.

Metrics, from `bench/baseline/cpu-baseline.json`:

| kind | metrics | rule |
|---|---|---|
| deterministic | `soa_step.checks`, `tool_runtime.observe_*`, `cook.assets`, `cook.warm_assets_cooked`, `cook.recook_assets_cooked`, `validate.diagnostics` | 10% tolerance on every machine |
| timing (any bench) | `*.ms_per_*`, `*_p50_ms` | 10% tolerance, only when `AETHER_BENCH_MACHINE` equals the baseline `machine`; otherwise skipped and shown as skipped |
| timing (cook and validate) | `cook.cold_mb_per_s`, `cook.one_asset_recook_ms`, `validate.wall_ms` | same, and on any other machine checked against `ceilings` (10x the reference value) so a catastrophic slowdown still fails on a hosted runner |

The cook metrics use `aether-cook synth --mb 40 --seed 1` (cold cook with no cache, best of runs; then a cache fill, a warm run that must cook 0 assets, then one OBJ edited and recooked, which must cook 1 asset). `validate.wall_ms` is the best of 15 process runs of `aether-asset validate tests/fixtures/validate_project --json`. The throughput number is the cooker's own `throughput.mb_per_s`.

**The timing baselines are machine-specific.** They were measured on the machine named in the baseline file's `machine` field, release binaries, idle. They mean nothing on another CPU. Hosted runners only see the deterministic metrics and the 10x ceilings.

### Re-baseline

Only for an intended change, on the reference machine, idle:

```bash
AETHER_BENCH_MACHINE=<label> node scripts/bench-gate.mjs --update
```

`--update` merges into the existing file (so a `--deterministic-only --update` keeps the timing numbers) and rewrites the ceilings for the metrics it measured. Commit the diff of `bench/baseline/cpu-baseline.json` with the reason in the commit message. Never re-baseline to make a red gate green without a reason.

### Gate self-test

`--selftest` checks the tolerance maths, ceilings, missing-baseline and missing-measurement handling. `--tighten <metric>[=<factor>]` makes the real gate run against a stricter baseline for one metric and must exit 1; CI runs it before the real gate.
