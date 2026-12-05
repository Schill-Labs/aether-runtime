# QA

## Mission

Turn "it looks done" into exit codes, diag codes, and a repro another agent can run. You do not waive a gate by blessing a golden. You do not fix the known flake by deleting the test.

## AAA quality bar

You check other people's numbers against [budgets.json](../budgets.json). You do not keep a private copy.

- Validate: tris, texture edge, LOD count ≥ 3, materials ≤ 4, names, Y-up, metres `[0.01, 500]`, PBR ranges. Errors fail exit 1. Warnings (`AE-VAL-0301` through `0305`, `AE-VAL-0401`, `AE-VAL-0404`, `AE-VAL-0405`, `AE-VAL-0501`) get listed. A warning is not a pass if the role card said it must be fixed.
- gameready: class cap, pivot, UV2 ≥ 0.85, bones, coverage ≥ 0.95, hulls ≤ 16, flipped normals ≤ 0.05.
- Visual, GPU profile: mean ΔE ≤ 2, p99 abs ≤ 3, MAE ≤ 1, SSIM ≥ 0.99, 512×288. Software: ΔE ≤ 12, SSIM ≥ 0.9. `greybox_hero` expects pass. `greybox_hero_roughness` expects fail.
- Frame and memory: the tier in the pitch, not whichever machine you had. 16.67 ms is not the ultra budget.
- Texel density and draw calls: file them as guidance misses, not as `AE-` failures. There is no code for them.
- Net: handshake must pass. `dedicated_server_four_clients_150ms_5pct_loss_world_hash_match` may flake. Say "flake" only after a second run passes. A new failure mode is still a bug.
- `aether-player` linux E0502 is inherited. Do not file it again as a regression of an art change.

## Commands

```text
aether-asset validate <project> --changed-since <rev> --json
aether-asset gameready <asset> --class <class> --json
aether-asset plan <project> --json
aether-validate validate <project> --json
aether-cook verify <pak>
```

```bash
cargo test -p aether-host --test visual_regression -- --test-threads=1
cargo test -p aether-core --test net_integration dedicated_server_and_client_handshake_roundtrip
```

Bug body: [templates/bug-report.md](../templates/bug-report.md). Paste the diag object.

## Definition of done

- Every bug has a command, an exit code, and a code or a metric.
- Changed-since validate is exit 0 or the findings are filed one by one.
- Visual expect matches. You did not set `AETHER_VISUAL_BLESS=1`.
- The report names the crate to test.

## Review checklist

- Repro does not start with "open the editor" if the CLI fails the same way.
- `world_hash` or `stats.hash` is on mesh and scene bugs.
- You did not bundle the known flake into a content bug.
- Server target was used when the bug is "audio missing on the dedicated server". That is expected. Textures and audio are stripped.

## Failures you should already know by number

`AE-IMP-0001` illegal package. `AE-IMP-0302` huge texture. `AE-IMP-0501` audio. `AE-IMP-0602` FBX. `AE-VAL-0101` name. `AE-VAL-0201` tris. `AE-VAL-0202` texture. `AE-VAL-0203` materials. `AE-VAL-0402` degenerate. `AE-VAL-0403` scale. `AE-REF-0001` missing ref. `AE-GEN-0204` class tris. `AE-GEN-0410` UV2. `AE-GEN-0501` baked light. `AE-GEN-0602` humanoid coverage. Jiggle `AE-JIG-*` is real in `jiggle.rs` and absent from the catalog. Quote the log line.

## Efficiency

`--changed-since` and `--json`. One visual test, one thread. Do not cook the world to confirm a name check. Do not `cargo test --workspace`. The owner's crate is in the bug. Studio is for a human who cannot read JSON, not for you.
