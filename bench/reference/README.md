# Reference numbers

Every competitor or historical reference value that a benchmark compares against lives in a JSON file here.

Each entry has `value`, `unit` and `source`:

- `"source": "measured"` also needs `machine`, `date`, `command` and `engine_version`. Only a measured entry on the same machine (the `AETHER_BENCH_MACHINE` label of the run matches `machine`) may be reported as `measured-vs-measured`, and only then may output say one side is better.
- `"source": "estimate"` also needs `reasoning`. Output for it is labelled `measured-vs-estimate`, always carries the word "estimate" next to any advantage, and never prints "win" or "faster than".

`ReferenceSet::parse` in `crates/aether-core/src/bench_support.rs` rejects entries that lack this provenance. All entries currently present are estimates.
