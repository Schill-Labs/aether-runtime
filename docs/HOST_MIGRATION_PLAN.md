# Aether Engine Host Migration Plan (ETAS v12)

This document specifies how host migration works on top of **ETAS v12** (`aether_core::etas_net`)
for listen-server sessions over any `EtasTransport` backend (UDP, Steam Networking Sockets relay,
or Epic Online Services P2P relay). It is a design specification; live host migration is not yet
implemented in `etas_session.rs`.

> **Current Replication Scope Note**: ETAS v12 currently replicates its own parallel
> `ReplicatedWorldState` structs (`actors`, `inventories`, `world_objects`, `world_flags`,
> `weather`, `vehicles`, `ai_entities`, `custom_components`). It is not yet wired into the
> engine's gameplay subsystems (`survival.rs`, `narrative.rs`, `character_ai.rs`, `human_ai.rs`,
> `shooter.rs`), and `aether-player` renders replicated entities as primitive cubes/markers
> capped at 256 visible world objects. Host migration will transfer `ReplicatedWorldState` once
> those subsystems are bridged onto it.

## 1. Goals and Failure Model

1. **Planned handoff ("Pass the Host")**: Zero data loss. The current host explicitly transfers
   world authority to a chosen peer, pauses simulation briefly during transfer, and resumes with
   every player, inventory, static object, vehicle, AI entity, weather state, and world flag intact.
2. **Unplanned host crash or drop**: Bounded data loss. Every connected client already holds a
   live replica of all shared world state (`ReplicatedWorldState`) plus periodic world checkpoints
   (e.g. every 180 s). If the host disappears, a surviving peer can take over with at most the
   in-flight unacknowledged tail (typically < 1 s for live replicated state, or at most one autosave
   interval if resuming from disk).
3. **Split-brain prevention**: No two peers may ever act as host for the same world simultaneously.

## 2. ETAS v12 Protocol Extensions Required

### 2.1 Monotonic `host_epoch: u32`
- Add `host_epoch: u32` (starting at `1`) to `EtasServerWelcome`, `SessionToken`, and the ETAS v12
  AEAD AAD (`"ETAS" || version(12) || session_id || host_epoch || direction || packet_nonce`).
- Any ETAS v12 datagram or state update carrying an epoch strictly less than a client's highest
  observed `host_epoch` is dropped immediately. This fences a stalled or partitioned previous host.

### 2.2 Candidate Election (Unplanned Drop)
- While connected, the host periodically broadcasts a compact `PeerDirectory` on
  `EtasChannel::ReliableOrdered` listing `(client_id, peer_id, rtt_ms, joined_tick, eligible)`.
  Because `PeerId` is transport-opaque (`PeerId::Udp(SocketAddr)` or `PeerId::Relay(u64)`), the
  same directory format works identically across UDP and future Steam/EOS relay transports.
- When a client's `last_heard` exceeds `HOST_LOSS_DETECT_MS` (5,000 ms):
  1. The client enters `EtasClientState::Migrating` and freezes local authoritative mutations.
  2. Each surviving peer deterministically ranks eligible candidates by:
     - Lowest rolling `rtt_ms` bucket (25 ms buckets to avoid jitter ties),
     - Highest stability score (fewest retransmits / disconnects),
     - Earliest `joined_tick`,
     - Lowest `client_id` as final deterministic tie-breaker.
  3. The top-ranked candidate promotes itself to `EtasServerConfig::listen(...)` with
     `host_epoch = prev_epoch + 1`, seeds `EtasServer::world` from its own latest
     `ReplicatedWorldState`, and announces `HostPromote { host_epoch, new_host_peer_id }`.
  4. If the top-ranked candidate is unreachable within 3,000 ms, peers advance to candidate #2.

### 2.3 Planned Handoff ("Pass the Host")
1. **Pause & Drain**: Current host stops accepting new `ClientRpc`s, drains pending reliable queues
   (`all_clients_idle()` or 2 s timeout), and forces a save checkpoint.
2. **State Transfer**: Current host encodes `world.encode_compressed_snapshot(0)` (including
   world-level metadata and private container ownership map) using columnar delta + `lz4_flex`
   and streams it over `EtasChannel::ReliableBulk` to the designated successor.
3. **Key Rotation & Server Identity Handoff**: Successor generates a fresh ephemeral X25519 key
   pair, a fresh server-only CSPRNG `token_secret` (never derived from the shared room key), and
   a new `host_epoch = prev_epoch + 1`. The outgoing host announces the successor's static X25519
   public key (`new_server_static_pub`) over the authenticated channel before handoff so clients
   pin the successor's identity. All peers perform a fast ETAS v12 stateless-cookie + dual-DH
   handshake with the successor, deriving brand-new forward-secret ChaCha20-Poly1305 directional
   keys via HKDF-SHA256 and receiving freshly minted session tokens bound to the new session IDs.
4. **Resume**: Successor verifies every peer's `world_hash()` matches its baseline (or sends a
   delta catchup), then broadcasts `SessionResumed { host_epoch, server_tick }`.

## 3. Handling In-Flight State & Edge Cases

- **Inventory transaction idempotency**: Attach a client-generated `tx_id: u64` to `InventoryTx`
  and retain the last 256 committed `(client_id, tx_id)` pairs inside `ReplicatedWorldState`.
  If a client retries an unacked transaction against the new host, the server deduplicates it so
  items can never be duplicated or lost across migration.
- **Vehicles & seats**: Any occupant whose client did not reconnect within `MIGRATION_GRACE_MS`
  (10,000 ms) is cleanly ejected via `exit_vehicle_seat`, freeing the seat for remaining players.
- **Lag-compensation history**: `LagCompHistory` and the ETAS integer-mm `EtasTimeline` are reset
  on the new host at `host_epoch` bump; weapon hit checks immediately following migration clamp
  rewind to the available post-migration history window (0..200 ms).
- **NAT / Relay (`EtasTransport`)**: When running over a future Steam Networking Sockets or Epic
  Online Services relay implementing `EtasTransport`, `PeerId::Relay(u64)` identifies each peer
  without exposing raw IP addresses, requiring zero changes to ETAS v12 encryption, handshake, or
  replication layers.

## 4. Verification Plan (When Implemented)

1. Start a 4-player ETAS v12 listen-server session under 100 ms RTT and 5% loss, mutate 1,000
   objects and inventories, trigger planned Pass-the-Host from Player 1 to Player 2, continue
   mutating, and assert all 4 world hashes match with zero lost inventory items.
2. Kill Player 1's process abruptly without graceful disconnect, verify Player 2 promotes within
   8 seconds, Players 3 and 4 reconnect with fresh X25519 session keys, and all 3 surviving world
   hashes match.
3. Replay packets from the killed old host (`host_epoch = 1`) against the migrated session
   (`host_epoch = 2`) and assert 100% rejection.
