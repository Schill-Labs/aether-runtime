# ETAS v12 Networking Verification Summary (2026-12-04)

- **Branch**: `ag/network`
- **Code commit**: `202429fd608654d207e6624b180a6119b7a4de1b`
- **Protocol**: **ETAS v12** (`aether_core::etas_net`) — sole compiled network protocol across dedicated server, listen server, clients, and `aether-host` (`netcode.rs`, `net_transport.rs`, and `EtasSealedDatagram` deleted).
- **Cryptography & Identity**: Audited RustCrypto crates (`x25519-dalek`, `hkdf`, `hmac`, `sha2`, `chacha20poly1305`, `getrandom`, `zeroize`, `subtle`). Stateless HMAC retry cookies before X25519 work (<0.41x reply ratio), dual-DH (`dh_ee || dh_es` + pinned static X25519 `ServerIdentityKey`), full ClientHello+ServerChallenge transcript hash bound into HKDF `info`, non-`Clone` `SessionCipher`, `resume_token` sent exclusively inside encrypted `ClientAuth` (never in plaintext Hello), server-only CSPRNG `token_secret` signing with constant-time verification and `session_id` binding, and no-silent-trust CLI (`--connect` requires `--server-pub-hex` unless `--insecure-friends-coop` is explicitly passed with warning).
- **Server Authority & Judge**: **ON by default** (`allow_client_world_rpcs = false`). All RPC authority gaps closed, chained per-client input token bucket (1/tick sustained, burst 3, max 2/tick), `VehicleDrive` queued under input budget, `EnterVehicle` 4.0 m reach check, `EtasServerEngine` judge strictly confirms hits and marks `out_of_play` only on `HP == 0` (cleared on `respawn_actor`), bounded `EtasTimeline` pruning, reliable-queue overflow disconnects, RPC rate limiting + 1024 B component cap, schema-validated `SetCustomComponent`, and global/per-client/bounds/HP world-object validation.
- **Compression**: `lz4_flex` over columnar-delta world snapshots with `checked_add` overflow protection, remaining-bytes count cap before allocation, 32 MB pre-alloc cap, and random/truncated/overflowing-delta fuzz corpus.
- **Pluggable Transport (`EtasTransport`)**: Two-tier `UdpTransport` / `SimulatedUdpTransport` (256 protected verified peers + 64-slot oldest-evicting unverified ring so junk floods cannot lock out joins) and `InMemoryTransport` (per-transport MTU including 1170-byte EOS P2P cap). Steam/EOS relay backends will plug behind `EtasTransport` in a separate stream.

## Honest Current Replication Scope

- ETAS v12 currently replicates its own parallel `ReplicatedWorldState` structs (`actors`, `inventories`, `world_objects`, `world_flags`, `weather`, `vehicles`, `ai_entities`, `custom_components`).
- It is **not yet wired** into the engine's separate gameplay simulation modules (`survival.rs`, `narrative.rs`, `character_ai.rs`, `human_ai.rs`, `shooter.rs`).
- The windowed `aether-player` currently visualizes replicated actors and world objects as primitive cubes/markers capped at **256** visible world objects.

## Measured Results

### 1. 5-Node Dedicated Server Proof (Authority ON, Pinned Identity, 150 ms RTT, 5% Loss)
- Command: `cargo test --locked -j 2 -p aether-core --test net_integration -- --nocapture`
- Policy: `allow_client_world_rpcs = false`, all 4 clients pin `expected_server_pub`.
- **All 5 world hashes matched bit-for-bit**: `e039732493131194e5dfa70ce085ea31a44a4f39a98470eca8a0c9dd774b2270`
- **ETAS replay digest**: `ab5b55bea82c07971a4faa3e1aa3b26be3c8fab0423b0f0d01650f8b7fc61cbd`
- **Server tick cost (unoptimized dev build)**: mean `1.89 ms` (`1888.6 us`), p95 `5.99 ms` (`5986.6 us` < `16.67 ms` 60 Hz budget), max `9.38 ms` (`9383.6 us`)
- **Average client wire bandwidth**: TX `16.3 KB/s` (`16647.0 B/s`), RX `50.5 KB/s` (`51703.4 B/s`)
- **Client 4 rejoin at 150 ms RTT / 5% loss**: `818.72 ms` (`11850 B` raw -> `1011 B` compressed)

### 2. 10,000-Changed-Objects Late-Join Proof (Synthetic Grid vs. Realistic Varied Scene)
- **Synthetic regular grid (best-case columnar delta)**: `170344 B` raw -> `1029 B` `lz4_flex` compressed (**`165.54x`** ratio, `2` chunks); 50 live mid-transfer mutations buffered and replayed -> `10050` objects, bit-exact `world_hash()` match; LAN `27.98 ms`, WAN (150 ms RTT / 5% loss) `846.30 ms`.
- **Realistic varied 10,000 objects (scattered 3D positions, varied sectors, kinds, tiers, rotations, HP, owners, sparse IDs)**: `221073 B` raw -> `202233 B` `lz4_flex` compressed (**`1.09x`** ratio, `220` chunks); LAN `127.18 ms`, bit-exact `world_hash()` match.

### 3. Transport-Agnostic Parity Proof (`UdpTransport` vs `InMemoryTransport`, Authority ON)
- `UdpTransport` `world_hash`: `76e2416609ce3ddc9d84c3acc8914040bc553a41f7f41a52e300c22965a86cc5`
- `InMemoryTransport` `world_hash`: `76e2416609ce3ddc9d84c3acc8914040bc553a41f7f41a52e300c22965a86cc5`

### 4. Security, Authority, DoS, Judge & MTU Suite (24/24 Passed)
- `non_lethal_hit_allows_move_and_fire_and_respawn_clears_out_of_play`
- `captured_hello_contains_no_resume_token_bytes`
- `udp_junk_peer_flood_does_not_lock_out_legitimate_client` (270 distinct UDP sockets flood junk packets -> legitimate UDP client still joins immediately)
- `etas_timeline_remains_bounded_over_long_run` (600 ticks with players + AI -> pruned timeline stays bounded)
- `vehicle_enter_distance_check_and_drive_rate_budget` (distant `EnterVehicle` rejected; 30 `VehicleDrive` RPCs in 3 ticks budget-capped)
- `challenger_speed_hack_input_flood_is_budget_capped` (verified fails at `3.000 m > 0.85 m` when budget is disabled)
- `weapon_fire_miss_in_etas_judge_applies_zero_damage`
- `reliable_queue_overflow_disconnects_and_rpc_rate_limit_blocks_flood`
- `world_object_bounds_hp_global_cap_and_unregistered_component_rejected`
- `challenger_adversarial_packets_and_cheat_rejection` (all 6 RPC holes under shipped defaults)
- `challenger_forged_token_with_shared_key_cannot_hijack_or_escalate`
- `challenger_mitm_with_shared_key_fails_pinned_server_identity`
- `challenger_dos_cookie_anti_amplification_and_hostile_sequences` (200 unverified hellos + byte-for-byte verified Hello replay rejected)
- `etas_judge_verdict_governs_moves_out_of_play_and_200ms_rewind_cap`
- `client_auth_failure_resets_handshake_and_retries`
- `in_memory_transport_respects_eos_1170_mtu`

### 5. Live Windowed DX12 Proofs (`run_dx12_two_window_proof.ps1`, Authority ON, Pinned Identity, Strict Assertions)
- Script: `evidence/network/2026-12-04-etas-v12/run_dx12_two_window_proof.ps1` (fails non-zero on any actor count, object count, or world hash mismatch)
- Sanitized log: `evidence/network/2026-12-04-etas-v12/dx12_proof.log`
- **Proof A — Dedicated server + 2 DX12 windows** (`freeze-at-tick=500`, `dx12_dedicated_p1.json`, `dx12_dedicated_p2.json`): P1 presented `647` frames, P2 presented `776` frames, `actors = 2` on both, `objects = 18` on both, **bit-exact identical `world_hash`**: `0b48bcd9934739ef90e924ae8fd3a5b6bde552363a842b88ff89831635d4effc` (`247.78 ms` / `312.98 ms` late join).
- **Proof B — Listen-server DX12 window + 1 remote DX12 guest** (`freeze-at-tick=450`, `dx12_listen_host.json`, `dx12_listen_guest.json`): Host presented `1076` frames, Guest presented `666` frames (`220.47 ms` late join), `actors = 2` on both, `objects = 18` on both, **bit-exact identical `world_hash`**: `76b8d792cd6d6a66acd8b682dc3efd6f295ac6020006f66102c5c645a1ac53f5`.
