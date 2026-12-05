# WP8: real game-state replication over ETAS

Only ETAS is used. Steam/EOS is on hold and was not touched.

## What was wrong (audit)

- Remote players and objects arrived as cube placeholders, capped at 256 objects.
- The dedicated server ran no gameplay.
- The "MP PIE" button only set a status string.

## Status by id

| id | status | evidence |
|---|---|---|
| net.replication | real | `net_replication/entities.rs` (`ReplicationGraph`, `ReplEntity`, wire codec), `etas_session/repl.rs` (server send, client projection). Tests: `thirteen_hundred_scene_entities_and_remote_characters_reach_both_clients`, `legacy_world_objects_beyond_256_are_projected_within_view_radius_only`, `views_are_identical_regardless_of_join_order` (`tests/net_replication_world.rs`). Remote players become `EtasActor_*` scene entities with the `biped_shooter` animated character; the player rebuilds its character system on `take_avatar_change()` (`aether-player/src/main.rs`, test `etas_runtime_hook_spawns_and_syncs_remote_multiplayer_avatars`). |
| net.relevancy | real | 64 m spatial hash grid (`InterestGrid`), cell-crossing queries, per-client priority accumulators under a per-tick byte budget, per-entity cull distance, always-relevant and team-only flags. Tests: `relevancy_follows_the_player_and_never_sends_distant_entities`, unit tests in `entities.rs`. |
| net.dormancy | real | Entities that stop changing cost nothing (work is driven by the change log); clients are told once. Test `dormant_entities_cost_nothing_and_wake_when_touched`. Benchmark: 9,000 of 10,000 entities dormant. |
| net.push_model | real | `TrackedMap` (`net_replication/tracked.rs`) stamps every mutable access; no manual dirty call exists. Tests: `any_mutation_of_replicated_state_is_picked_up_without_a_dirty_call`, `every_mutation_path_leaves_a_change_record`. |
| net.interpolation | real | `InterpBuffer` + `ViewClock` (render 100 ms behind, eased; 200 ms bounded extrapolation; teleport snap above 20 m). Tests: `remote_entity_motion_is_smooth_between_30hz_snapshots`, `remote_player_is_interpolated_and_the_local_player_is_not`. |
| net.network_prediction, req.auto_prediction | real | `PredictedRegistry` / `PredictedStates` / `ErrorSmoother` (`net_replication/predict.rs`). Components registered as predicted are stepped on the client with each input, reconciled against `MSG_PREDICTED_STATE`, rolled back and replayed on mismatch, with the visual error smoothed. Tests: `predicted_component_matches_the_server_without_any_rollback`, `server_correction_rolls_the_component_back_and_replays_inputs`, `actor_misprediction_is_smoothed_instead_of_popping`; replay count asserted in unit test `predict.rs` (`replayed_inputs == 2`). |
| net.rpcs | real | `RpcRegistry`/`RpcDef` (direction, reliable or unreliable channel, typed args schema, max payload, rate limit, validator) in `net_replication/rpc.rs`. Tests: `client_rpc_is_validated_rate_limited_and_acknowledged`, `malicious_rpc_bytes_are_rejected_by_the_server_and_counted`, `server_multicast_and_targeted_rpcs_reach_the_right_clients`. |
| net.dedicated_server | real | `aether-player/src/server.rs`: `HeadlessSim` runs the canonical `step_sim_tick` (physics, scripts, logic graphs) every 60 Hz tick with no window, renderer, audio device or GPU, then publishes the replicated scene. The hard-coded seeded inventory and fake world-object seeding were removed. Tests: `dedicated_server_runs_the_real_simulation_and_replicates_its_result`, `dedicated_server_smoke_reports_boot_memory_and_sim_cost`. Boot time and RSS are reported (see numbers). |
| net.network_emulation | real | `NetConditionProfile::parse` presets (`lan`, `wan`, `mobile`, `harsh`, or `lag=,jitter=,loss=,dup=,reorder=,seed=`), virtual clock for exact tests, `UdpTransport::bind_with_profile`. Player CLI `--net-profile` (`cli.rs`, `main.rs`); editor PIE passes it to every process. Tests: `net_profile_specs_parse_presets_and_overrides`, `virtual_clock_delivers_exactly_at_the_configured_delay`, `emulated_loss_is_reproducible_for_a_seed`, `udp_transport_bound_with_a_profile_reports_and_changes_it`, `net_profile_flag_parses_presets_and_rejects_nonsense`, `emulated_transport_binds_with_a_profile`. |
| ed.pie_multiplayer | real (launch logic tested; windows not driven by tests) | `aether-studio/src/ship_porter.rs`: the button exports the open scene, starts a headless `aether-player --dedicated-server` on a free loopback port, reads the server identity key from its log, then starts N windowed `--connect` clients pinned to it, each with per-process logs; Stop (and Drop) kills them all. Client count and net-profile preset are panel controls. The session secret travels in the environment, not on the command line. Tests: `pie_command_lines_cover_server_clients_and_emulation`, `server_identity_is_read_from_the_server_log`, `pie_start_reports_a_missing_player_binary`. The process launch itself was not exercised in an automated test (needs a built `aether-player` beside the editor and a display). |
| net.agent_cal_lockstep | real, re-scoped | CAL is documented as an agent-side determinism checker, not a game protocol (`aether-agent/src/net.rs` header; the unverifiable "beats Unity/Unreal" claims were removed). New `run_etas_probe` and tool `net_etas_probe` push the agent world through a real ETAS server and clients and report convergence and bytes. Tests: `etas_probe_replicates_agent_poses_to_every_client`, tool call in `lib.rs` net test. |

## Measured numbers

Replication benchmark (release, in-memory transport, simulated 60 Hz time, 100 players, 10,000 replicated entities, 10% of them moving every tick, 180 warm-up ticks then 600 measured ticks):

```
cargo run --release --offline --locked -j 2 -p aether-core --example net_replication_bench -- --players 100 --objects 10000 --ticks 600
```

| metric | value |
|---|---|
| bandwidth per client (downstream) | 113.5 KB/s (930 kbit/s) |
| server total upstream | 11.62 MB/s |
| server CPU per tick | mean 5.5-5.7 ms, p95 12.1-12.2 ms, p99 15.9-19.8 ms (two runs) |
| client CPU per player per tick | about 44-46 us |
| entities visible per client | about 685 of 10,000 |
| dormant entities | 9,000 of 10,000 |

Bandwidth is exact and repeatable (counted ticks). CPU depends on the machine; a run under load showed a mean of 8.5 ms and a p95 of 24 ms, which would exceed a 16.7 ms budget at the tail, so treat 100 players with 1,000 entities changing per tick as near the limit of one core, not comfortably inside it. The same 100 players with 10,000 static entities cost the same as 100 players alone (mean 2.7 ms vs 2.9 ms), which is the dormancy result.

Note: the server limits simultaneous handshakes to 64 (flood guard), so the benchmark joins players in waves of 32.

Dedicated server, headless, running the real simulation (debug build of `aether-player`, 431-entity scene, 300 ticks; a release build will be faster, this is the measured build):

```
aether-player --scene scenes/coliseum_anim.aether --dedicated-server 127.0.0.1:0 --smoke-frames 300 --report-json out.json
```

| metric | value |
|---|---|
| boot (bind, simulation build, first publish; excludes reading the scene file) | 4.3 ms |
| resident memory at ready | 17.1 MB |
| resident memory after 300 ticks (peak) | 41.5 MB |
| gameplay simulation step | 1.76 ms mean per tick (debug build) |
| ETAS tick (network side, no clients) | 37 us mean, 55 us p95 |

The same numbers are written to the `--report-json` file (`boot_ms`, `rss_bytes`, `peak_rss_bytes`, `sim_cost_us_mean`).

## Not done / limits

- The multiplayer PIE launch is tested at the command-line and log-parsing level, not by starting real processes.
- Rendering of a remote avatar depends on the animated-character system; the player test checks the system picks the avatar up and adds a skinned mesh to the snapshot.
- aether-host and aether-render test suites were not re-run (the disk filled during the run); the whole workspace compiles and passes clippy with `-D warnings` including every host target.
- Server CPU at 100 players is close to the single-core 60 Hz budget when many entities move every tick (numbers above).
