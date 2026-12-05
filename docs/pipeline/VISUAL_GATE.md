# Visual gate

Agents check a frame against a stored golden before they call a shot done. The gate does not render. It loads `tests/visual/cases.json`, asks the caller for a PNG per shot, and diffs that PNG with `compare_image` (SSIM, MAE, mean CIE76 ΔE, 99th-percentile channel diff, heatmap).

Heatmaps are written under `evidence/agent/eyes/visual/` because that is the existing `compare_image` write sandbox. The report is `evidence/agent/eyes/visual/report.json` (`schema` is `aether.visual.v1`). One object, `ok`, and a `shots` array. Each shot has `passed`, `reason`, `failed_metrics`, `metrics`, `heatmap_path`, and `golden`.

`profiles.gpu` is the tight band for a real GPU with TAA off. `profiles.software` is strictly looser, for a CPU or WARP adapter that will not match the GPU golden pixel for pixel. It is a tolerance profile, not a second renderer. There is no software golden in this tree.

GPU shots are compiled into `visual_regression` and do not run unless both are set: `AETHER_GPU=1` and `--ignored`. Cloud and CPU CI stay green without a device. Goldens are not in git yet, so both cases are marked `pending`. `missing_golden` on a case that is not pending is a failure, not a pass.

## Cases

`tests/visual/cases.json`

| id | expect | what |
|---|---|---|
| `greybox_hero` | pass | 512×288, camera eye `[4, 2.2, 6]`, target `[0, 0.8, 0]`, fov 40°. One `iron_forged` box. |
| `greybox_hero_roughness` | fail | The same frame after roughness +0.3. Compared to the `greybox_hero` golden. Must trip the gpu profile. |

Passing shots have no `perturb`. Failing shots name `compares_to` and a non-zero `roughness_delta` in `[-1, 1]`.

## Commands

CPU logic (no device, no goldens). This is what CI can run today:

```bash
cargo test -p aether-host --test visual_regression -- --test-threads=1
```

That covers the case file, a missing golden, bless logging, an unchanged shot repeated 3 times, a roughness-sized image break that must fail, and a small drift that fails `gpu` and passes `software`.

### Generate goldens on a Windows GPU machine

From the repo root. Pin the backend you will use for every later check. DX12 is the usual Windows choice. The test opens a session with TAA off, renders `greybox_hero`, and writes `tests/visual/goldens/greybox_hero.png`. The roughness shot is a negative control and is not saved.

```powershell
$env:AETHER_GPU = "1"
$env:AETHER_GPU_BACKEND = "dx12"
$env:AETHER_VISUAL_BLESS = "1"
cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1
```

Bless appends a line to `evidence/agent/eyes/visual/bless.log` (`bless`, case id, sha256, path) and prints the same line. Look at the PNG. Commit `tests/visual/goldens/*.png` when the frame is the one you want. Do not commit `evidence/`.

Vulkan or Metal instead of DX12: set `AETHER_GPU_BACKEND` to `vulkan` or `metal`. The default is `primary` (whatever wgpu picks). Goldens are valid only for the backend that wrote them.

### Check goldens

Unset bless. The same test renders the hero three times and fails if any pass misses the gpu profile or the three metric sets differ. It then raises roughness by 0.3 and fails if that frame still matches.

```powershell
$env:AETHER_GPU = "1"
$env:AETHER_GPU_BACKEND = "dx12"
Remove-Item Env:AETHER_VISUAL_BLESS -ErrorAction SilentlyContinue
cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1
```

Linux or macOS, same flags:

```bash
AETHER_GPU=1 AETHER_GPU_BACKEND=vulkan cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1
```

A software adapter that cannot hit the gpu band:

```bash
AETHER_GPU=1 AETHER_VISUAL_PROFILE=software cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1
```

`AETHER_GPU` must be the string `1`. Anything else, including an empty value, skips the device. `--ignored` alone does not open a GPU.

## Report

`ok` is true only when every shot met its `expect`. A passing shot fails when `mean_delta_e`, `p99_abs_diff`, or `mae` is over its max, or `ssim` is under its min. The bound itself still passes. A failing shot fails the gate when the diff stays inside the band (`expected_fail_but_matched`).

`compare_image` now also returns `mean_delta_e` and `p99_abs_diff`. See `docs/agent/EYES_AND_PROOF.md`.

## CI

`.github/workflows/ci-gates.yml` runs the gate: CPU logic tests on Windows and Linux, a render on the runner's software adapter (WARP or lavapipe) with `profiles.software`, and an optional `[self-hosted, windows, gpu]` job with the tight `gpu` profile that uploads the heatmaps when it fails. See [CI_GATES.md](CI_GATES.md).

A case with `"pending": true` in `cases.json` has no golden yet: a missing golden is reported as `pending_golden` and does not fail, and the render still runs. Any other missing golden fails with `missing_golden` and a `hint` that says how to bless. A pending case whose golden exists fails with `pending_but_golden_exists`, so remove the flag when you commit the golden. Bless stays a local action on the real GPU.
