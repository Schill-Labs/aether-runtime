# Creature AI headless evidence

These runs use the Windows worktree's unoptimized test profile with debug symbols and incremental compilation disabled. Cargo used two jobs. Timings are wall-clock values from the test process while the machine was shared. They cover synthetic scenes. The timings below came from the built Rust test executables with one test thread.

| Measurement | Scope | Result |
| --- | --- | --- |
| Wall placement | One 3 m wall on a seam, two sectors and two class profiles, including graph stitching | 11.253 ms |
| Wall removal | Same wall and profiles, restoring static bakes and stitching | 0.045 ms |
| Path following and ORCA | 80 agents in opposing pairs, 160 ticks, including arrival checks | 0.181 ms/tick, closest pair 0.846 m |
| Full AI world | 80 agents in 20 packs, 100 ticks in four open sectors, including decisions, path queries, avoidance and movement | 1.304 ms/tick mean, 8.953 ms maximum, 152 path queries, all 80 moved more than 0.5 m |
| Hut wall removal | Two sectors, including the fixed tick that drains the carve event | 11.071 ms |
| Hut pursuit | 237 ticks after the wall removal, with four agents | 0.018 ms/tick mean |

## Hut replay

The fixture uses seed 117, a fixed 0.05 s simulation step, and a 3 m breakable wall section. Before the opening, the pack moved on the exterior and no agent entered or attacked. After the opening, the entity-ordered entry ticks were 272, 48, 74, and 43. The first strike occurred at tick 43. The test checks each wall crossing and verifies that all members entered. It then checks the transition to scatter, outward movement and suppression of attacks during the flare. A second run with the same seed must produce identical entry ticks, attack events, positions and animation callback counts.

Flare measurement positions are shown in XZ metres, rounded to three decimals.

| Entity | Before flare | After the scatter window |
| --- | --- | --- |
| 1 | (12.323, 8.460) | (11.603, 9.107) |
| 2 | (14.418, 7.611) | (12.444, 7.344) |
| 3 | (12.690, 8.005) | (11.321, 8.020) |
| 4 | (13.802, 7.121) | (12.626, 6.600) |

The same suite verifies that a closed door interrupts an active crossing, an open door permits passage between disconnected nav polygons, and a cornered creature retries escape routes until it leaves an active flare.

## Reproduction

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
cargo test --locked -j 2 -p aether-core -- --nocapture --test-threads=1
```

Set the optional AETHER_EXTERNAL_ARCHETYPES environment variable to an archetype file outside this repository to also run external data validation. The measured run loaded three archetypes from an external file.

## Verification

| Check | Result |
| --- | --- |
| `cargo test --locked --offline -j 2 -p aether-core -p aether-agent -p aether-host` | Passed |
| `cargo test --locked --offline -j 2 -p aether-player` | Passed, 12 tests |
| `cargo test --locked --offline -j 2 -p aether-studio --lib` | Passed, 21 tests |
| `node saas/self-check.mjs` | Passed |
| Strict workspace Clippy | Stopped at the known `needless_range_loop` in `crates/aether-core/src/playtest.rs:458` |
| Workspace Clippy with `-D warnings -A clippy::needless_range_loop` | Passed after correcting the test iterator lint |

The top-level Cargo commands ran serially. The existing host tests started their built-in player builds, which used the same target directory and acquired its build lock in turn. The standalone external-content check also exercised the file-absent skip.

