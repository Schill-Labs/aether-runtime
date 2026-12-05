# Scripting measurements

Run started on 2026-12-05 at 01:14 UTC on an AMD Ryzen 7 8700F with 16 logical processors and Windows NT 10.0.26300.0. Rust was 1.99.1 for x86_64-pc-windows-msvc. The Cargo dev profile was unoptimized with debug assertions enabled, debug info disabled, and incremental compilation disabled. Cargo used two jobs and the worktree's target directory. The machine was shared with other builds.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
cargo run --offline --locked -j 2 -p aether-core --example script_cost
```

| Operation | Timed calls | Total time | Mean per call |
| --- | ---: | ---: | ---: |
| Luau lifecycle tick | 600,000 | 6,619.7032 ms | 11,032.839 ns |
| Original VM trigger | 600,000 | 823.2072 ms | 1,372.012 ns |
| Plain Rust tick | 600,000 | 4.2752 ms | 7.125 ns |
| Rust input read through `ScriptWorld` | 600,000 | 103.2634 ms | 172.106 ns |
| Rust input read through `Binding::call` | 600,000 | 122.8849 ms | 204.808 ns |
| Luau tick with one input binding | 600,000 | 8,594.4612 ms | 14,324.102 ns |
| Luau tick with literal increment | 600,000 | 4,248.2117 ms | 7,080.353 ns |
| Edit one Luau file with 1,000 attached instances | 1 | 301.7802 ms | 301.7802 ms |

The first three rows ran 600 ticks on 1,000 entity states after 20 warm-up ticks. Each tick incremented the corresponding local counter. The timed Luau path included lifecycle dispatch and entity liveness checks. The VM used its public bytecode trigger entry point. The driver verified all final counters outside the measured interval.

The shared Rust binding added 32.703 ns per input read by subtraction within this run. In the single-entity Luau pair, replacing the literal increment with an input binding added 7,243.749 ns per tick. That difference includes the Lua-to-Rust call, value conversion, and the world input lookup. Each row used the same action value and validated its result.

The reload replaced one source file used by all 1,000 attached instances. The measured interval included staging and swapping the instances. The driver verified that every state was preserved and that the new tick code used the preserved counter.

These are single-run development-build measurements. Frame timing, optimized-build cost, and performance on other machines remain unmeasured.

## Release build (lead's verification run)

`cargo run --offline --locked --release -p aether-core --example script_cost`, same machine, shared
with other builds, `debug_assertions=false`:

| Case | ns per call |
| --- | --- |
| Luau `on_tick`, 1,000 entities x 600 ticks | 4,614 |
| Luau single entity, bound | 2,310 |
| Luau single entity, control | 1,139 |
| Existing script VM | 169 |
| Plain Rust | 0.8 |
| Input read, direct | 46.6 |
| Input read, shared binding | 57.8 |
| Hot reload of one file used by 1,000 instances | 48.1 ms |

At about 4.6 us per call, 1,000 scripted entities cost about 4.6 ms per tick. That is too slow for
the target; the per-call overhead (about 1.1 us even for the control case) is the first thing to
cut. Open work, not done in this branch.
