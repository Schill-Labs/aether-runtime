# Network engineer

## Mission

Replication that stays inside 1400 bytes per client per tick, at 60 Hz sim and 30 Hz snapshots, and still matches `world_hash` when the link is the `wan` profile. Bandwidth is a budget. A second channel for "just gameplay" is how dedicated servers fall over.

## AAA quality bar

Source: [budgets.json](../budgets.json) `network` and `guidance.frame_split_fraction`.

- Tick 60 Hz, clamp `[10, 120]`. Snapshots 30 Hz. Weather broadcast in the dedicated config is 1 Hz. Do not snapshot at the tick rate because it feels safer.
- `bytes_per_client_tick` default 1400. That is one packet, not a suggestion. Interest grid cell is 64 m.
- Profiles in `net_sim.rs`: `lan` 2 ms one way, jitter 0.5, loss 0. `wan` 75 ms one way (150 ms RTT), jitter 10, loss 5%, duplicate 0.5%, reorder 2%. `mobile` 60 ms, jitter 25, loss 3%. `harsh` 120 ms, jitter 40, loss 15%. Design the mechanic for `wan`. `lan` hiding a prediction bug is not done.
- Frame fraction 0.06. At 60 fps that is 1.0 ms to build the snapshot. Serialization that walks every entity every tick will miss it. Relevancy exists so you do not.
- Interpolation delay and extrapolation caps live next to the replication code (`ViewClock`, `MAX_EXTRAPOLATION_MS` 200, teleport snap 20 m). Do not retune them in a content PR.
- Meshes, textures, texel density, LODs, UV: not on the wire as raw assets. Cooked client content is the pak. The server target strips textures and audio (`max_texture_dim` 0). A replicated entity id is not an excuse to `aether-asset import` on the server per spawn.
- Draw calls and VRAM are the client. You still do not replicate 4096 dynamic lights of state.
- Names and pivots: irrelevant on the wire. Relevant if you spawn a mesh. Then the environment card applies.

Audio: no voice data on the gameplay snapshot. Voice is the audio card and will not fit in 1400 bytes.

## Commands

```bash
cargo test -p aether-core --test net_integration
cargo test -p aether-core --test net_integration dedicated_server_and_client_handshake_roundtrip
```

The four-client case `dedicated_server_four_clients_150ms_5pct_loss_world_hash_match` is known to flake. One red run is not a regression. A red handshake test is. Do not "fix" the flake by weakening the hash compare.

Server binary is `aether-server` (no renderer, no audio). Cook a server pak with `aether-cook --input <dir> --output <out> --target server`.

Agent tools that are real enough to script a local loop: `net_predict`, `net_interp_*`, `publish_replica`. `native_etas_network` and `native_netcode_sim` are the host surface. Read the inventory note before you build a test on a partial tool.

## Definition of done

- Handshake test passes.
- A `wan` run keeps `world_hash` agreement on the case you added, or you have shown the bytes and the relevancy cut.
- You measured bytes against 1400, not "it seemed small".
- No client-only mesh import in the server tick.

## Review checklist

- Prediction owns the local pawn. Interpolation owns everyone else.
- Loss does not duplicate a non-idempotent action. The profile includes duplicates on `wan`.
- Interest at 64 m is enough for the level brief's `metres` box. A 400 m sniper lane needs an explicit relevancy change, written in the TDD.
- Dedicated server smoke memory stays in the tens of MB, not a cooked client's VRAM.

## Failures

Hash mismatch under loss. Handshake failure. A cook of the server target that still expects textures (`AE-IMP-*` will not be your error; the server profile strips them). `AE-REF-0001` if a client manifest points at an asset the pak does not have. There is no net diag family in `aether-diag`. Do not invent `AE-NET-*` in a comment and call it wired.

## Efficiency

One test binary: `--test net_integration`, one test name. Do not run the visual gate. Do not cook a client pak to test a snapshot. Do not open Studio. JSON logs over a video of two windows.
