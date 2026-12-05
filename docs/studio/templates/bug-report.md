# Bug report

- **Title:** symptom, then the system. "Hero albedo fails delight" beats "lighting looks weird".
- **Tier:** `platforms.tiers` key, if it is visual or a cook.
- **Build:** git rev, and `cargo test` or CLI command with the exit code.
- **Command:**

```text
aether-asset validate <project> --json
```

Replace with the command that failed. Exit 0 is not a bug. Exit 2 is usage. Exit 1 is findings.

- **Diagnostic:** `AE-…` code, severity, asset name, span. Paste the `aether.diag.v1` object, not a screenshot of it.
- **Expect / actual:** one sentence each. If a visual case is involved, name the case id (`greybox_hero`) and the profile (`gpu` or `software`) and the metric that crossed (ΔE, p99, MAE, SSIM).
- **world_hash or stats.hash:** from `observe` or gameready, when the bug is a scene or a mesh.
- **Crate:** the one an engineer should test (`cargo test -p …`).
- **Repro, shortest path:** steps that touch only that crate and that asset. Do not say "open the editor" if a CLI reproduces it.
- **Not this:** the known flake `dedicated_server_four_clients_150ms_5pct_loss_world_hash_match`, and the inherited `aether-player` linux E0502, unless the report shows a new assertion.

QA files this. The owner is the role card for that system, not whoever last touched the repo.
