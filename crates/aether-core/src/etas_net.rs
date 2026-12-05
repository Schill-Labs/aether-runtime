//! Sentience-Interactive ETAS Protocol v12 — Tickless Event-Time Authoritative Networking.
//!
//! Pure safe Rust implementation of the ETAS protocol pillars:
//! 1. Protocol constants & nanosecond timing configuration
//! 2. Typed nanosecond time domains (`Nanos`, `EventTime`, `ViewTime`, `WireTime`, etc.)
//! 3. Tickless 4 ms judging window, 200 ms rewind cap, trade-window voiding & echo-clock lead
//! 4. Integer fixed-point millimeter kinematics (`PosMm`, `VelMmS`) & continuous `EtasTimeline`
//! 5. Canonical `(judged_time, client_id, seq)` causal order, bounded ring-buffer `EtasDecisionLog`
//!    with SHA-256 replay digests, and tickless `EtasServerEngine`
//! 6. Session-keyed ChaCha20-Poly1305 AEAD framing & handshake (`etas_session` / `net_crypto`)
//! 7. Stage 4–5 multi-shard scoped-frontier resolution & epoch-fenced entity handoffs
//! 8. 6-face Hilbert ground cells & zero-allocation binary-search `EtasZoneTable`
//! 9. Keyed idempotent custody ledger (`EtasCustodyLedger`)

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

// ============================================================================
// 1. Protocol Constants
// ============================================================================

/// Wire & replay protocol version for Sentience-Interactive ETAS (v12: ChaCha20-Poly1305 AEAD,
/// X25519 + HKDF-SHA256 handshake, whole-game-state replication, and `lz4_flex` late join).
pub const ETAS_PROTOCOL_VERSION: u32 = 12;

pub use crate::etas_session::*;
pub use crate::net_sim::{
    BandwidthStats, EtasTransport, EtasTransportEvent, InMemoryNetwork, InMemoryTransport,
    NetConditionProfile, PeerId, SimulatedUdpTransport, TransportChannelHint, UdpTransport,
};
/// Reserved shard identifier for the authoritative World Service.
pub const ETAS_WORLD_SHARD_ID: u32 = 0;
/// Default judging window `C` (4 ms in nanoseconds).
pub const ETAS_JUDGING_WINDOW_NS: i64 = 4_000_000;
/// Default echo-clock lead slack (100 µs in nanoseconds).
pub const ETAS_LEAD_SLACK_NS: i64 = 100_000;
/// Default maximum lag-compensation rewind cap `R_max` (200 ms in nanoseconds).
pub const ETAS_REWIND_CAP_NS: i64 = 200_000_000;
/// Default heartbeat interval (4 ms in nanoseconds).
pub const ETAS_HEARTBEAT_NS: i64 = 4_000_000;

const NS_PER_SEC: i128 = 1_000_000_000;
const NS_PER_MS: i64 = 1_000_000;
const DEFAULT_HIT_RADIUS_MM: i64 = 500;

// ============================================================================
// 2. Typed Nanosecond Time Newtypes
// ============================================================================

macro_rules! define_time_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        pub struct $name(i64);

        impl $name {
            /// Construct from raw nanoseconds.
            #[inline]
            pub const fn new(ns: i64) -> Self {
                Self(ns)
            }

            /// Return the underlying nanosecond value.
            #[inline]
            pub const fn get(self) -> i64 {
                self.0
            }

            /// Construct from milliseconds (saturating on overflow).
            #[inline]
            pub const fn from_millis(ms: i64) -> Self {
                Self(ms.saturating_mul(NS_PER_MS))
            }

            /// Checked addition of a nanosecond delta.
            #[inline]
            pub const fn checked_add(self, delta: Nanos) -> Option<Self> {
                match self.0.checked_add(delta.0) {
                    Some(v) => Some(Self(v)),
                    None => None,
                }
            }

            /// Checked subtraction of a nanosecond delta.
            #[inline]
            pub const fn checked_sub(self, delta: Nanos) -> Option<Self> {
                match self.0.checked_sub(delta.0) {
                    Some(v) => Some(Self(v)),
                    None => None,
                }
            }
        }
    };
}

define_time_newtype!(
    /// Signed nanosecond duration / offset.
    Nanos
);
define_time_newtype!(
    /// Authoritative judged event-time on the simulation timeline.
    EventTime
);
define_time_newtype!(
    /// Client-observed view-time used for bounded lag-compensation queries.
    ViewTime
);
define_time_newtype!(
    /// Server receipt timestamp when a datagram arrives off the wire.
    WireTime
);
define_time_newtype!(
    /// Client-claimed event timestamp carried inside an input packet.
    ClaimedTime
);
define_time_newtype!(
    /// Server processing / wall-clock monotonic timestamp.
    ProcTime
);
define_time_newtype!(
    /// Client local monotonic clock timestamp.
    LocalTime
);
define_time_newtype!(
    /// Global world-service reference timestamp.
    WorldTime
);

// ============================================================================
// 3. Timing Configuration
// ============================================================================

/// Authoritative ETAS timing parameters controlling judging, rewind, and trade windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasTimingConfig {
    /// Judging window `C`: inputs are clamped to `[arrival - C, arrival]`.
    pub judging_window: Nanos,
    /// Safety margin subtracted from minimum observed one-way offset for stamp lead.
    pub lead_slack: Nanos,
    /// Maximum rewind duration `R_max` for hit-test `ViewTime` clamping.
    pub rewind_cap: Nanos,
    /// Heartbeat cadence for frontier advancement.
    pub heartbeat: Nanos,
    /// Grace window after `out_of_play` during which simultaneous trades remain valid.
    pub trade_window: Nanos,
}

impl EtasTimingConfig {
    /// Recommended starting ETAS v11 configuration.
    pub const STARTING: Self = Self {
        judging_window: Nanos::new(ETAS_JUDGING_WINDOW_NS),
        lead_slack: Nanos::new(ETAS_LEAD_SLACK_NS),
        rewind_cap: Nanos::new(ETAS_REWIND_CAP_NS),
        heartbeat: Nanos::new(ETAS_HEARTBEAT_NS),
        trade_window: Nanos::new(0),
    };

    /// Validate that all timing invariants hold.
    pub fn validate(&self) -> Result<(), String> {
        if self.judging_window.get() <= 0 {
            return Err("judging_window must be > 0".to_string());
        }
        if self.lead_slack.get() < 0 {
            return Err("lead_slack must be >= 0".to_string());
        }
        if self.lead_slack.get() >= self.judging_window.get() {
            return Err("lead_slack must be strictly less than judging_window".to_string());
        }
        if self.rewind_cap.get() < 0 {
            return Err("rewind_cap must be >= 0".to_string());
        }
        if self.heartbeat.get() <= 0 {
            return Err("heartbeat must be > 0".to_string());
        }
        if self.trade_window.get() < 0 {
            return Err("trade_window must be >= 0".to_string());
        }
        Ok(())
    }
}

impl Default for EtasTimingConfig {
    fn default() -> Self {
        Self::STARTING
    }
}

// ============================================================================
// 4. Tickless Judging & Echo-Clock Calibration
// ============================================================================

/// Clamp a client's `claimed` timestamp strictly into `[arrival - C, arrival]`.
#[inline]
pub fn judge_input_time(
    arrival: WireTime,
    claimed: ClaimedTime,
    cfg: &EtasTimingConfig,
) -> EventTime {
    let upper = arrival.get();
    let lower = upper.saturating_sub(cfg.judging_window.get().max(0));
    EventTime::new(claimed.get().clamp(lower, upper))
}

/// Clamp a client's `view` timestamp strictly into `[judged - R_max, judged]`.
#[inline]
pub fn clamp_view_time(judged: EventTime, view: ViewTime, cfg: &EtasTimingConfig) -> ViewTime {
    let upper = judged.get();
    let lower = upper.saturating_sub(cfg.rewind_cap.get().max(0));
    ViewTime::new(view.get().clamp(lower, upper))
}

/// Returns `true` iff `action` occurred at or after `out_of_play + trade_window`,
/// meaning the acting entity was already voided before the action took effect.
#[inline]
pub fn was_void_before(
    out_of_play: EventTime,
    action: EventTime,
    trade_window: Nanos,
) -> bool {
    let cutoff = out_of_play.get().saturating_add(trade_window.get().max(0));
    action.get() >= cutoff
}

/// Sliding window of recent `(arrival - packet_time)` samples used to compute
/// conservative client stamp lead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoClockWindow {
    samples: VecDeque<Nanos>,
    max_samples: usize,
}

impl EchoClockWindow {
    /// Create a new echo-clock window retaining at most `max_samples` (minimum 1).
    pub fn new(max_samples: usize) -> Self {
        let cap = max_samples.max(1);
        Self {
            samples: VecDeque::with_capacity(cap),
            max_samples: cap,
        }
    }

    /// Record a new `(arrival - packet_time)` observation.
    pub fn record_sample(&mut self, arrival: WireTime, packet_time: ClaimedTime) {
        let offset = Nanos::new(arrival.get().saturating_sub(packet_time.get()));
        self.record_offset(offset);
    }

    /// Record a pre-computed nanosecond offset observation.
    pub fn record_offset(&mut self, offset: Nanos) {
        if self.samples.len() == self.max_samples {
            self.samples.pop_front();
        }
        self.samples.push_back(offset);
    }

    /// Minimum observed `(arrival - packet_time)` in the current window.
    pub fn min_observed(&self) -> Option<Nanos> {
        self.samples.iter().copied().min()
    }

    /// Number of samples currently stored in the window.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Returns `true` if no samples have been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Compute the conservative stamp lead (`min_observed - lead_slack`).
    /// Returns `Nanos(0)` if the window is empty.
    pub fn stamp_lead(&self, lead_slack: Nanos) -> Nanos {
        self.min_observed().map_or(Nanos::new(0), |min_obs| {
            Nanos::new(min_obs.get().saturating_sub(lead_slack.get()))
        })
    }
}

impl Default for EchoClockWindow {
    fn default() -> Self {
        Self::new(64)
    }
}

// ============================================================================
// 5. Integer Fixed-Point Millimeter Kinematics & Continuous EtasTimeline
// ============================================================================

/// 3D position in integer millimeters (deterministic, zero float drift).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PosMm {
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

impl PosMm {
    /// Construct a position in millimeters.
    #[inline]
    pub const fn new(x: i64, y: i64, z: i64) -> Self {
        Self { x, y, z }
    }

    /// Convert meters `[f32; 3]` to integer millimeters (non-finite components map to 0).
    pub fn from_meters_f32(m: [f32; 3]) -> Self {
        Self {
            x: meters_to_mm(m[0]),
            y: meters_to_mm(m[1]),
            z: meters_to_mm(m[2]),
        }
    }

    /// Convert integer millimeters to meters `[f32; 3]`.
    pub fn to_meters_f32(self) -> [f32; 3] {
        [
            (self.x as f64 / 1000.0) as f32,
            (self.y as f64 / 1000.0) as f32,
            (self.z as f64 / 1000.0) as f32,
        ]
    }
}

/// 3D velocity in integer millimeters per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VelMmS {
    pub vx: i64,
    pub vy: i64,
    pub vz: i64,
}

impl VelMmS {
    /// Construct a velocity in millimeters per second.
    #[inline]
    pub const fn new(vx: i64, vy: i64, vz: i64) -> Self {
        Self { vx, vy, vz }
    }

    /// Convert meters/second `[f32; 3]` to integer millimeters/second.
    pub fn from_meters_f32(m_per_s: [f32; 3]) -> Self {
        Self {
            vx: meters_to_mm(m_per_s[0]),
            vy: meters_to_mm(m_per_s[1]),
            vz: meters_to_mm(m_per_s[2]),
        }
    }

    /// Convert integer millimeters/second to meters/second `[f32; 3]`.
    pub fn to_meters_f32(self) -> [f32; 3] {
        [
            (self.vx as f64 / 1000.0) as f32,
            (self.vy as f64 / 1000.0) as f32,
            (self.vz as f64 / 1000.0) as f32,
        ]
    }
}

#[inline]
fn meters_to_mm(v: f32) -> i64 {
    if !v.is_finite() {
        return 0;
    }
    let scaled = (f64::from(v) * 1000.0).round();
    if scaled >= i64::MAX as f64 {
        i64::MAX
    } else if scaled <= i64::MIN as f64 {
        i64::MIN
    } else {
        scaled as i64
    }
}

/// Piecewise-linear constant-velocity trajectory segment evaluated in exact `i128` arithmetic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectorySegment {
    pub start_time: EventTime,
    pub start_pos: PosMm,
    pub vel: VelMmS,
    pub revision: u32,
}

impl TrajectorySegment {
    /// Evaluate exact millimeter position at `t` using `i128` intermediates:
    /// `pos + vel * (t - start_time) / 1_000_000_000`.
    pub fn eval_at(&self, t: EventTime) -> PosMm {
        let dt_ns = i128::from(t.get()) - i128::from(self.start_time.get());
        let dx = (i128::from(self.vel.vx) * dt_ns) / NS_PER_SEC;
        let dy = (i128::from(self.vel.vy) * dt_ns) / NS_PER_SEC;
        let dz = (i128::from(self.vel.vz) * dt_ns) / NS_PER_SEC;

        PosMm {
            x: clamp_i128_to_i64(i128::from(self.start_pos.x) + dx),
            y: clamp_i128_to_i64(i128::from(self.start_pos.y) + dy),
            z: clamp_i128_to_i64(i128::from(self.start_pos.z) + dz),
        }
    }
}

#[inline]
fn clamp_i128_to_i64(v: i128) -> i64 {
    v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Exact integer millimeter ray-capsule hit test (`i128` cross-product formulation, zero floats).
///
/// Tests whether `target_pos` lies within `radius_mm` of the forward ray starting at
/// `shooter_pos` along `aim_dir_mm`.
pub fn capsule_hit_test_mm(
    shooter_pos: PosMm,
    aim_dir_mm: [i64; 3],
    target_pos: PosMm,
    radius_mm: i64,
) -> bool {
    if radius_mm < 0 {
        return false;
    }

    let dx = i128::from(aim_dir_mm[0]);
    let dy = i128::from(aim_dir_mm[1]);
    let dz = i128::from(aim_dir_mm[2]);
    let d_len_sq = dx
        .saturating_mul(dx)
        .saturating_add(dy.saturating_mul(dy))
        .saturating_add(dz.saturating_mul(dz));
    if d_len_sq == 0 {
        return false;
    }

    let tx = i128::from(target_pos.x) - i128::from(shooter_pos.x);
    let ty = i128::from(target_pos.y) - i128::from(shooter_pos.y);
    let tz = i128::from(target_pos.z) - i128::from(shooter_pos.z);

    let r = i128::from(radius_mm);
    let r_sq = r.saturating_mul(r);

    let dot = tx
        .saturating_mul(dx)
        .saturating_add(ty.saturating_mul(dy))
        .saturating_add(tz.saturating_mul(dz));

    if dot < 0 {
        // Target is behind shooter; closest point on forward ray is shooter_pos.
        let dist_sq = tx
            .saturating_mul(tx)
            .saturating_add(ty.saturating_mul(ty))
            .saturating_add(tz.saturating_mul(tz));
        return dist_sq <= r_sq;
    }

    // Perpendicular distance satisfies: perp_dist^2 * |d|^2 == |to_target x d|^2.
    let cx = ty.saturating_mul(dz).saturating_sub(tz.saturating_mul(dy));
    let cy = tz.saturating_mul(dx).saturating_sub(tx.saturating_mul(dz));
    let cz = tx.saturating_mul(dy).saturating_sub(ty.saturating_mul(dx));
    let cross_sq = cx
        .saturating_mul(cx)
        .saturating_add(cy.saturating_mul(cy))
        .saturating_add(cz.saturating_mul(cz));

    cross_sq <= r_sq.saturating_mul(d_len_sq)
}

/// Continuous per-entity trajectory segment history supporting exact event-time
/// and rewound view-time queries.
#[derive(Clone, Debug, Default)]
pub struct EtasTimeline {
    entities: BTreeMap<u32, Vec<TrajectorySegment>>,
}

/// Maximum retained trajectory segments per entity in [`EtasTimeline`] after pruning.
pub const MAX_TIMELINE_SEGMENTS_PER_ENTITY: usize = 64;

impl EtasTimeline {
    /// Create an empty timeline.
    pub fn new() -> Self {
        Self {
            entities: BTreeMap::new(),
        }
    }

    /// Insert or update a trajectory segment for `entity_id` in chronological order.
    pub fn apply_segment(&mut self, entity_id: u32, seg: TrajectorySegment) {
        let history = self.entities.entry(entity_id).or_default();
        let pos = history.partition_point(|s| s.start_time < seg.start_time);
        if pos < history.len() && history[pos].start_time == seg.start_time {
            if seg.revision >= history[pos].revision {
                history[pos] = seg;
            }
        } else {
            history.insert(pos, seg);
        }
        if history.len() > MAX_TIMELINE_SEGMENTS_PER_ENTITY {
            let excess = history.len() - MAX_TIMELINE_SEGMENTS_PER_ENTITY;
            history.drain(0..excess);
        }
    }

    /// Prune trajectory segments strictly older than `cutoff`, preserving the single most-recent
    /// segment at or before `cutoff` for each entity so rewind samples remain valid.
    pub fn prune_older_than(&mut self, cutoff: EventTime) {
        for history in self.entities.values_mut() {
            if history.len() <= 1 {
                continue;
            }
            let first_after = history.partition_point(|s| s.start_time <= cutoff);
            if first_after > 1 {
                history.drain(0..(first_after - 1));
            }
            if history.len() > MAX_TIMELINE_SEGMENTS_PER_ENTITY {
                let excess = history.len() - MAX_TIMELINE_SEGMENTS_PER_ENTITY;
                history.drain(0..excess);
            }
        }
    }

    /// Remove all trajectory history for a despawned or disconnected entity.
    pub fn remove_entity(&mut self, entity_id: u32) {
        self.entities.remove(&entity_id);
    }

    /// Total number of stored trajectory segments across all entities.
    pub fn total_segments(&self) -> usize {
        self.entities.values().map(Vec::len).sum()
    }

    /// Sample an entity's exact integer millimeter position at `EventTime`.
    pub fn sample_entity(&self, entity_id: u32, t: EventTime) -> Option<PosMm> {
        let history = self.entities.get(&entity_id)?;
        let idx = history.partition_point(|s| s.start_time <= t);
        if idx == 0 {
            None
        } else {
            Some(history[idx - 1].eval_at(t))
        }
    }

    /// Sample an entity's exact integer millimeter position at a rewound `ViewTime`.
    pub fn sample_entity_at_view(&self, entity_id: u32, view: ViewTime) -> Option<PosMm> {
        self.sample_entity(entity_id, EventTime::new(view.get()))
    }

    /// Return the latest trajectory segment for `entity_id`, if any.
    pub fn latest_segment(&self, entity_id: u32) -> Option<&TrajectorySegment> {
        self.entities.get(&entity_id).and_then(|h| h.last())
    }

    /// Exact integer millimeter ray-capsule hit test (delegates to [`capsule_hit_test_mm`]).
    pub fn capsule_hit_test_mm(
        shooter_pos: PosMm,
        aim_dir_mm: [i64; 3],
        target_pos: PosMm,
        radius_mm: i64,
    ) -> bool {
        capsule_hit_test_mm(shooter_pos, aim_dir_mm, target_pos, radius_mm)
    }
}

// ============================================================================
// 6. Canonical Causal Order, Decision Log & Tickless Server Engine
// ============================================================================

/// Canonical total causal ordering key: `(judged_time, client_id, seq)`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EtasDecisionKey {
    pub judged_time: EventTime,
    pub client_id: u32,
    pub seq: u32,
}

/// Client action carried inside an [`EtasInputPacket`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EtasClientAction {
    Move {
        vel: VelMmS,
    },
    Fire {
        view_time: ViewTime,
        target_entity: u32,
        aim_dir_mm: [i64; 3],
    },
    WorldEdit {
        cell_hilbert: u64,
        delta_mm: i32,
    },
}

/// Unjudged client input packet submitted to an ETAS server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasInputPacket {
    pub client_id: u32,
    pub entity_id: u32,
    pub seq: u32,
    pub claimed_time: ClaimedTime,
    pub action: EtasClientAction,
}

/// Deterministic authoritative outcome recorded for every resolved input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasDecisionRecord {
    pub key: EtasDecisionKey,
    pub entity_id: u32,
    pub applied: bool,
    pub hit_target: Option<u32>,
    pub result_pos: PosMm,
}

/// Maximum decision records retained in memory by [`EtasDecisionLog`].
pub const MAX_DECISION_LOG_RECORDS: usize = 4_096;

/// Bounded ring-buffer canonical decision log supporting bit-exact SHA-256 replay verification.
///
/// Older records beyond `max_records` are folded into a rolling SHA-256 eviction chain so memory
/// stays strictly bounded while `replay_digest_hex()` remains deterministic and bit-exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasDecisionLog {
    records: VecDeque<EtasDecisionRecord>,
    max_records: usize,
    total_recorded: u64,
    evicted_chain_hash: [u8; 32],
}

impl Default for EtasDecisionLog {
    fn default() -> Self {
        Self::new()
    }
}

impl EtasDecisionLog {
    /// Create an empty decision log with the default ring capacity ([`MAX_DECISION_LOG_RECORDS`]).
    pub fn new() -> Self {
        Self::with_capacity(MAX_DECISION_LOG_RECORDS)
    }

    /// Create an empty decision log retaining at most `max_records` recent entries.
    pub fn with_capacity(max_records: usize) -> Self {
        let cap = max_records.max(1);
        Self {
            records: VecDeque::with_capacity(cap.min(256)),
            max_records: cap,
            total_recorded: 0,
            evicted_chain_hash: [0u8; 32],
        }
    }

    fn hash_record(hasher: &mut Sha256, rec: &EtasDecisionRecord) {
        hasher.update(rec.key.judged_time.get().to_le_bytes());
        hasher.update(rec.key.client_id.to_le_bytes());
        hasher.update(rec.key.seq.to_le_bytes());
        hasher.update(rec.entity_id.to_le_bytes());
        hasher.update([u8::from(rec.applied)]);
        match rec.hit_target {
            Some(target) => {
                hasher.update([1u8]);
                hasher.update(target.to_le_bytes());
            }
            None => {
                hasher.update([0u8]);
                hasher.update(0u32.to_le_bytes());
            }
        }
        hasher.update(rec.result_pos.x.to_le_bytes());
        hasher.update(rec.result_pos.y.to_le_bytes());
        hasher.update(rec.result_pos.z.to_le_bytes());
    }

    /// Append a resolved decision record, folding evicted entries into `evicted_chain_hash`.
    pub fn push(&mut self, record: EtasDecisionRecord) {
        if self.records.len() >= self.max_records {
            if let Some(old) = self.records.pop_front() {
                let mut h = Sha256::new();
                h.update(self.evicted_chain_hash);
                Self::hash_record(&mut h, &old);
                self.evicted_chain_hash.copy_from_slice(&h.finalize());
            }
        }
        self.records.push_back(record);
        self.total_recorded = self.total_recorded.saturating_add(1);
    }

    /// Iterator over retained decision records in resolution order.
    pub fn iter(&self) -> impl Iterator<Item = &EtasDecisionRecord> {
        self.records.iter()
    }

    /// Number of retained decision records in the ring buffer.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Total number of decisions recorded since startup (including evicted ring entries).
    pub fn total_recorded(&self) -> u64 {
        self.total_recorded
    }

    /// Returns `true` if no decision records have been logged.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Compute the canonical SHA-256 hex digest over evicted chain + retained decision records.
    pub fn replay_digest_hex(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(ETAS_PROTOCOL_VERSION.to_le_bytes());
        hasher.update(self.total_recorded.to_le_bytes());
        hasher.update(self.evicted_chain_hash);
        for rec in &self.records {
            Self::hash_record(&mut hasher, rec);
        }
        let digest = hasher.finalize();
        encode_hex_lower(&digest)
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Tickless authoritative ETAS server engine.
#[derive(Clone, Debug)]
pub struct EtasServerEngine {
    pub timing: EtasTimingConfig,
    pub timeline: EtasTimeline,
    pub decision_log: EtasDecisionLog,
    pub out_of_play: HashMap<u32, EventTime>,
    pub pending: Vec<(EtasDecisionKey, EtasInputPacket)>,
    pub hit_radius_mm: i64,
    /// When `true` (standalone one-shot lethal mode), a judged `Fire` hit marks `target_entity`
    /// out-of-play immediately. Live sessions with HP pools set this to `false` and call
    /// [`Self::mark_out_of_play`] only when HP reaches 0 (clearing it on respawn).
    pub auto_out_of_play_on_hit: bool,
    pub world_edits: BTreeMap<u64, i64>,
    revisions: HashMap<u32, u32>,
}

impl EtasServerEngine {
    /// Create a new tickless server engine with the given timing configuration.
    pub fn new(timing: EtasTimingConfig) -> Self {
        Self {
            timing,
            timeline: EtasTimeline::new(),
            decision_log: EtasDecisionLog::new(),
            out_of_play: HashMap::new(),
            pending: Vec::new(),
            hit_radius_mm: DEFAULT_HIT_RADIUS_MM,
            auto_out_of_play_on_hit: true,
            world_edits: BTreeMap::new(),
            revisions: HashMap::new(),
        }
    }

    /// Spawn or initialize an entity on the timeline at `start_time`.
    pub fn spawn_entity(
        &mut self,
        entity_id: u32,
        start_time: EventTime,
        start_pos: PosMm,
        vel: VelMmS,
    ) {
        let rev = self.next_revision(entity_id);
        self.timeline.apply_segment(
            entity_id,
            TrajectorySegment {
                start_time,
                start_pos,
                vel,
                revision: rev,
            },
        );
    }

    /// Mark an entity as out-of-play at `time` (preserving the earliest out-of-play time).
    pub fn mark_out_of_play(&mut self, entity_id: u32, time: EventTime) {
        self.out_of_play
            .entry(entity_id)
            .and_modify(|existing| {
                if time < *existing {
                    *existing = time;
                }
            })
            .or_insert(time);
    }

    /// Clear out-of-play state for an entity (e.g. on respawn or disconnect cleanup).
    pub fn clear_out_of_play(&mut self, entity_id: u32) {
        self.out_of_play.remove(&entity_id);
    }

    /// Ingest a client packet arriving at `arrival`, clamp its claimed time into the
    /// judging window, queue it in `pending`, and return its judged `EventTime`.
    pub fn ingest_packet(&mut self, arrival: WireTime, pkt: EtasInputPacket) -> EventTime {
        let judged_time = judge_input_time(arrival, pkt.claimed_time, &self.timing);
        let key = EtasDecisionKey {
            judged_time,
            client_id: pkt.client_id,
            seq: pkt.seq,
        };
        self.pending.push((key, pkt));
        judged_time
    }

    /// Resolve all pending packets with `key.judged_time <= frontier` in strict canonical
    /// `(judged_time, client_id, seq)` order, appending each outcome to `decision_log`.
    pub fn resolve_up_to(&mut self, frontier: EventTime) -> Vec<EtasDecisionRecord> {
        let mut ready = Vec::new();
        let mut remaining = Vec::new();
        for item in self.pending.drain(..) {
            if item.0.judged_time <= frontier {
                ready.push(item);
            } else {
                remaining.push(item);
            }
        }
        self.pending = remaining;
        ready.sort_by_key(|(key, _)| *key);

        let mut resolved = Vec::with_capacity(ready.len());
        for (key, pkt) in ready {
            let current_pos = self
                .timeline
                .sample_entity(pkt.entity_id, key.judged_time)
                .unwrap_or_default();

            let is_void = self.out_of_play.get(&pkt.entity_id).is_some_and(|&oop| {
                was_void_before(oop, key.judged_time, self.timing.trade_window)
            });

            if is_void {
                let rec = EtasDecisionRecord {
                    key,
                    entity_id: pkt.entity_id,
                    applied: false,
                    hit_target: None,
                    result_pos: current_pos,
                };
                self.decision_log.push(rec);
                resolved.push(rec);
                continue;
            }

            let rec = match pkt.action {
                EtasClientAction::Move { vel } => {
                    let rev = self.next_revision(pkt.entity_id);
                    self.timeline.apply_segment(
                        pkt.entity_id,
                        TrajectorySegment {
                            start_time: key.judged_time,
                            start_pos: current_pos,
                            vel,
                            revision: rev,
                        },
                    );
                    EtasDecisionRecord {
                        key,
                        entity_id: pkt.entity_id,
                        applied: true,
                        hit_target: None,
                        result_pos: current_pos,
                    }
                }
                EtasClientAction::Fire {
                    view_time,
                    target_entity,
                    aim_dir_mm,
                } => {
                    let clamped_view = clamp_view_time(key.judged_time, view_time, &self.timing);
                    let hit = self
                        .timeline
                        .sample_entity_at_view(target_entity, clamped_view)
                        .is_some_and(|target_pos| {
                            EtasTimeline::capsule_hit_test_mm(
                                current_pos,
                                aim_dir_mm,
                                target_pos,
                                self.hit_radius_mm,
                            )
                        });
                    let hit_target = if hit {
                        if self.auto_out_of_play_on_hit {
                            self.mark_out_of_play(target_entity, key.judged_time);
                        }
                        Some(target_entity)
                    } else {
                        None
                    };
                    EtasDecisionRecord {
                        key,
                        entity_id: pkt.entity_id,
                        applied: true,
                        hit_target,
                        result_pos: current_pos,
                    }
                }
                EtasClientAction::WorldEdit {
                    cell_hilbert,
                    delta_mm,
                } => {
                    let entry = self.world_edits.entry(cell_hilbert).or_insert(0);
                    *entry = entry.saturating_add(i64::from(delta_mm));
                    EtasDecisionRecord {
                        key,
                        entity_id: pkt.entity_id,
                        applied: true,
                        hit_target: None,
                        result_pos: current_pos,
                    }
                }
            };

            self.decision_log.push(rec);
            resolved.push(rec);
        }

        resolved
    }

    fn next_revision(&mut self, entity_id: u32) -> u32 {
        let rev = self.revisions.entry(entity_id).or_insert(0);
        *rev = rev.wrapping_add(1);
        *rev
    }
}

impl Default for EtasServerEngine {
    fn default() -> Self {
        Self::new(EtasTimingConfig::STARTING)
    }
}

// ============================================================================
// 7. Stage 4–5 Multi-Shard Scoped-Frontier, 6-Face Hilbert Cells & Custody
// ============================================================================

/// Authoritative shard identifier (`0` is reserved for the World Service).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EtasShardId(pub u32);

/// Monotonic ownership epoch fencing cross-shard handoffs.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EtasEpoch(pub u64);

/// Authoritative cross-shard verdict for a proposed candidate action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EtasVerdict {
    Committed,
    Void,
}

/// Cross-shard action candidate proposed by a source shard to a target shard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasShardCandidate {
    pub key: EtasDecisionKey,
    pub source_shard: EtasShardId,
    pub target_entity: u32,
    pub target_shard: EtasShardId,
}

/// Epoch-fenced entity ownership handoff between two shards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasEntityHandoff {
    pub entity_id: u32,
    pub from_shard: EtasShardId,
    pub to_shard: EtasShardId,
    pub epoch: EtasEpoch,
    pub pos: PosMm,
    pub vel: VelMmS,
}

/// Per-shard authoritative state machine tracking owned entities, cross-shard frontiers,
/// candidate verdicts, and epoch-fenced handoffs.
#[derive(Clone, Debug)]
pub struct EtasShardMachine {
    pub shard_id: EtasShardId,
    pub epoch: EtasEpoch,
    pub owned_entities: BTreeSet<u32>,
    pub peer_frontiers: BTreeMap<EtasShardId, EventTime>,
    pub pending_candidates: BTreeMap<EtasDecisionKey, EtasShardCandidate>,
    pub verdicts: BTreeMap<EtasDecisionKey, EtasVerdict>,
    pub entity_out_of_play: BTreeMap<u32, EventTime>,
    pub entity_states: BTreeMap<u32, (PosMm, VelMmS)>,
}

impl EtasShardMachine {
    /// Create a new shard machine at epoch 0.
    pub fn new(shard_id: EtasShardId) -> Self {
        Self {
            shard_id,
            epoch: EtasEpoch(0),
            owned_entities: BTreeSet::new(),
            peer_frontiers: BTreeMap::new(),
            pending_candidates: BTreeMap::new(),
            verdicts: BTreeMap::new(),
            entity_out_of_play: BTreeMap::new(),
            entity_states: BTreeMap::new(),
        }
    }

    /// Register an entity as owned by this shard with its initial kinematics.
    pub fn add_entity(&mut self, entity_id: u32, pos: PosMm, vel: VelMmS) {
        self.owned_entities.insert(entity_id);
        self.entity_states.insert(entity_id, (pos, vel));
    }

    /// Advance the known event-time frontier for a peer shard (monotonic).
    pub fn advance_peer_frontier(&mut self, peer: EtasShardId, frontier: EventTime) {
        self.peer_frontiers
            .entry(peer)
            .and_modify(|existing| {
                if frontier > *existing {
                    *existing = frontier;
                }
            })
            .or_insert(frontier);
    }

    /// Compute the scoped frontier across `peers` (minimum reported frontier among all listed peers).
    /// Returns `None` if `peers` is empty or any listed peer has not yet reported a frontier.
    pub fn scoped_frontier(&self, peers: &[EtasShardId]) -> Option<EventTime> {
        if peers.is_empty() {
            return None;
        }
        let mut min_t: Option<EventTime> = None;
        for peer in peers {
            let t = *self.peer_frontiers.get(peer)?;
            min_t = Some(match min_t {
                Some(cur) => cur.min(t),
                None => t,
            });
        }
        min_t
    }

    /// Propose a cross-shard candidate to this shard.
    pub fn propose_candidate(&mut self, candidate: EtasShardCandidate) -> Result<(), String> {
        if candidate.target_shard != self.shard_id && candidate.source_shard != self.shard_id {
            return Err("candidate does not reference this shard".to_string());
        }
        self.pending_candidates.insert(candidate.key, candidate);
        Ok(())
    }

    /// Resolve a pending candidate into an authoritative `EtasVerdict` (idempotent by key).
    pub fn resolve_verdict(
        &mut self,
        key: EtasDecisionKey,
        trade_window: Nanos,
    ) -> Result<EtasVerdict, String> {
        if let Some(&existing) = self.verdicts.get(&key) {
            return Ok(existing);
        }
        let candidate = self
            .pending_candidates
            .remove(&key)
            .ok_or_else(|| "unknown candidate key".to_string())?;

        let verdict = if !self.owned_entities.contains(&candidate.target_entity)
            || self
                .entity_out_of_play
                .get(&candidate.target_entity)
                .is_some_and(|&oop| was_void_before(oop, key.judged_time, trade_window))
        {
            EtasVerdict::Void
        } else {
            EtasVerdict::Committed
        };

        self.verdicts.insert(key, verdict);
        Ok(verdict)
    }

    /// Commit an epoch-fenced entity handoff departing from or arriving at this shard.
    pub fn commit_handoff(&mut self, handoff: EtasEntityHandoff) -> Result<(), String> {
        if handoff.from_shard == handoff.to_shard {
            return Err("handoff source and destination shards must differ".to_string());
        }
        if handoff.from_shard == self.shard_id {
            if !self.owned_entities.remove(&handoff.entity_id) {
                return Err("cannot hand off entity not owned by this shard".to_string());
            }
            self.entity_states.remove(&handoff.entity_id);
            self.epoch = EtasEpoch(self.epoch.0.max(handoff.epoch.0));
            Ok(())
        } else if handoff.to_shard == self.shard_id {
            if handoff.epoch <= self.epoch {
                return Err("handoff epoch must strictly advance destination shard epoch".to_string());
            }
            self.owned_entities.insert(handoff.entity_id);
            self.entity_states
                .insert(handoff.entity_id, (handoff.pos, handoff.vel));
            self.epoch = handoff.epoch;
            Ok(())
        } else {
            Err("handoff does not involve this shard".to_string())
        }
    }
}

// ----------------------------------------------------------------------------
// 6-Face Hilbert Ground Cells & Zero-Alloc Zone Table
// ----------------------------------------------------------------------------

/// Ground cell on a 6-face cube-sphere addressed by Hilbert curve index.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EtasCellId {
    pub face: u8,
    pub level: u8,
    pub hilbert: u64,
}

impl EtasCellId {
    /// Construct and validate a 6-face Hilbert cell identifier (`face < 6`, `level <= 30`).
    pub fn new(face: u8, level: u8, hilbert: u64) -> Result<Self, String> {
        if face >= 6 {
            return Err(format!("face {face} out of range (expected 0..6)"));
        }
        if level > 30 {
            return Err(format!("level {level} exceeds maximum Hilbert order 30"));
        }
        let max_cells = 1u64 << (2 * u32::from(level));
        if hilbert >= max_cells {
            return Err(format!(
                "hilbert index {hilbert} out of range for level {level}"
            ));
        }
        Ok(Self {
            face,
            level,
            hilbert,
        })
    }
}

/// Convert 2D face grid coordinates `(i, j)` at Hilbert `order` (`0..=30`) to a Hilbert index.
pub fn face_ij_to_hilbert(order: u8, i: u32, j: u32) -> u64 {
    let order = order.min(30);
    if order == 0 {
        return 0;
    }
    let n = 1u64 << order;
    let mask = n - 1;
    let mut x = u64::from(i) & mask;
    let mut y = u64::from(j) & mask;
    let mut d: u64 = 0;
    let mut s = n >> 1;
    while s > 0 {
        let rx = u64::from((x & s) > 0);
        let ry = u64::from((y & s) > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = mask - x;
                y = mask - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        s >>= 1;
    }
    d
}

/// Convert a Hilbert index `h` at `order` (`0..=30`) back to 2D face grid coordinates `(i, j)`.
pub fn hilbert_to_face_ij(order: u8, h: u64) -> (u32, u32) {
    let order = order.min(30);
    if order == 0 {
        return (0, 0);
    }
    let n = 1u64 << order;
    let mut t = h;
    let mut x: u64 = 0;
    let mut y: u64 = 0;
    let mut s: u64 = 1;
    while s < n {
        let rx = 1 & (t >> 1);
        let ry = 1 & (t ^ rx);
        if ry == 0 {
            if rx == 1 {
                x = s - 1 - x;
                y = s - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        x += s * rx;
        y += s * ry;
        t >>= 2;
        s <<= 1;
    }
    (x as u32, y as u32)
}

/// Contiguous Hilbert range on a cube face owned by a shard and tagged with a zone name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasZoneEntry {
    pub face: u8,
    pub start_hilbert: u64,
    pub end_hilbert_exclusive: u64,
    pub shard_id: EtasShardId,
    pub zone_tag: String,
}

/// Sorted Hilbert-range lookup table mapping ground cells to `(EtasShardId, &str)`
/// via zero-allocation binary search.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasZoneTable {
    entries: Vec<EtasZoneEntry>,
}

impl EtasZoneTable {
    /// Create an empty zone table.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Insert a zone range and maintain sorted `(face, start_hilbert)` order.
    pub fn insert(&mut self, entry: EtasZoneEntry) -> Result<(), String> {
        if entry.face >= 6 {
            return Err(format!("face {} out of range (expected 0..6)", entry.face));
        }
        if entry.start_hilbert >= entry.end_hilbert_exclusive {
            return Err("zone range must be non-empty (start < end)".to_string());
        }
        let pos = self
            .entries
            .partition_point(|e| (e.face, e.start_hilbert) < (entry.face, entry.start_hilbert));
        self.entries.insert(pos, entry);
        Ok(())
    }

    /// Number of zone ranges in the table.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the table has no zone entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Zero-allocation binary-search lookup for `cell`.
    pub fn lookup(&self, cell: EtasCellId) -> Option<(EtasShardId, &str)> {
        let idx = self
            .entries
            .partition_point(|e| (e.face, e.start_hilbert) <= (cell.face, cell.hilbert));
        if idx == 0 {
            return None;
        }
        let entry = &self.entries[idx - 1];
        if entry.face == cell.face
            && cell.hilbert >= entry.start_hilbert
            && cell.hilbert < entry.end_hilbert_exclusive
        {
            Some((entry.shard_id, entry.zone_tag.as_str()))
        } else {
            None
        }
    }
}

// ----------------------------------------------------------------------------
// Keyed Idempotent Custody Ledger
// ----------------------------------------------------------------------------

/// Authoritative custodian of a persistent item or resource.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum EtasCustodian {
    WorldService,
    Shard(EtasShardId),
    Player(u32),
}

/// Keyed custody transfer request (idempotent on `key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasCustodyMove {
    pub key: EtasDecisionKey,
    pub item_id: u64,
    pub from: EtasCustodian,
    pub to: EtasCustodian,
}

/// Outcome of applying an [`EtasCustodyMove`] to an [`EtasCustodyLedger`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EtasMoveOutcome {
    Applied,
    DuplicateIdempotent,
    RejectedWrongOwner,
}

/// Keyed idempotent custody ledger guaranteeing single-owner conservation across retries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtasCustodyLedger {
    owners: BTreeMap<u64, EtasCustodian>,
    applied_keys: BTreeSet<EtasDecisionKey>,
}

impl EtasCustodyLedger {
    /// Create an empty custody ledger.
    pub fn new() -> Self {
        Self {
            owners: BTreeMap::new(),
            applied_keys: BTreeSet::new(),
        }
    }

    /// Register an item with its initial authoritative custodian.
    pub fn register_item(&mut self, item_id: u64, owner: EtasCustodian) {
        self.owners.insert(item_id, owner);
    }

    /// Query the current custodian of `item_id`.
    pub fn owner_of(&self, item_id: u64) -> Option<EtasCustodian> {
        self.owners.get(&item_id).copied()
    }

    /// Apply a custody move idempotently keyed by `mv.key`.
    pub fn apply_move(&mut self, mv: EtasCustodyMove) -> EtasMoveOutcome {
        if self.applied_keys.contains(&mv.key) {
            return EtasMoveOutcome::DuplicateIdempotent;
        }
        if self.owners.get(&mv.item_id) != Some(&mv.from) {
            return EtasMoveOutcome::RejectedWrongOwner;
        }
        self.owners.insert(mv.item_id, mv.to);
        self.applied_keys.insert(mv.key);
        EtasMoveOutcome::Applied
    }
}

// ============================================================================
// 9. Comprehensive Unit Tests (All 9 Pillars)
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_judging_window_clamping_and_config_validation() {
        let cfg = EtasTimingConfig::STARTING;
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.judging_window.get(), ETAS_JUDGING_WINDOW_NS);
        assert_eq!(cfg.lead_slack.get(), ETAS_LEAD_SLACK_NS);
        assert_eq!(cfg.rewind_cap.get(), ETAS_REWIND_CAP_NS);
        assert_eq!(cfg.heartbeat.get(), ETAS_HEARTBEAT_NS);

        let arrival = WireTime::from_millis(100);
        // Inside window [96ms, 100ms]
        let in_window = judge_input_time(arrival, ClaimedTime::from_millis(98), &cfg);
        assert_eq!(in_window, EventTime::from_millis(98));
        // Too old -> clamped to arrival - 4ms (96ms)
        let too_old = judge_input_time(arrival, ClaimedTime::from_millis(80), &cfg);
        assert_eq!(too_old, EventTime::from_millis(96));
        // Future claim -> clamped to arrival (100ms)
        let future = judge_input_time(arrival, ClaimedTime::from_millis(125), &cfg);
        assert_eq!(future, EventTime::from_millis(100));

        let bad_cfg = EtasTimingConfig {
            lead_slack: Nanos::from_millis(5),
            ..cfg
        };
        assert!(bad_cfg.validate().is_err());
    }

    #[test]
    fn test_echo_clock_window_stamp_lead() {
        let mut win = EchoClockWindow::new(4);
        assert!(win.is_empty());
        assert_eq!(win.stamp_lead(Nanos::new(ETAS_LEAD_SLACK_NS)), Nanos::new(0));

        win.record_sample(WireTime::from_millis(110), ClaimedTime::from_millis(100)); // 10ms
        win.record_sample(WireTime::from_millis(205), ClaimedTime::from_millis(200)); // 5ms
        win.record_sample(WireTime::from_millis(308), ClaimedTime::from_millis(300)); // 8ms
        assert_eq!(win.len(), 3);
        assert_eq!(win.min_observed(), Some(Nanos::from_millis(5)));
        assert_eq!(
            win.stamp_lead(Nanos::new(ETAS_LEAD_SLACK_NS)),
            Nanos::new(4_900_000)
        );
    }

    #[test]
    fn test_integer_mm_trajectory_and_200ms_rewind_hit_test() {
        let cfg = EtasTimingConfig::STARTING;
        let mut timeline = EtasTimeline::new();

        // Target starts at (0, 0, 10_000mm) at t=0 and moves +10_000 mm/s (+10 m/s) along +X.
        let start = PosMm::from_meters_f32([0.0, 0.0, 10.0]);
        let vel = VelMmS::from_meters_f32([10.0, 0.0, 0.0]);
        assert_eq!(start, PosMm::new(0, 0, 10_000));
        assert_eq!(vel, VelMmS::new(10_000, 0, 0));
        assert_eq!(start.to_meters_f32(), [0.0, 0.0, 10.0]);

        timeline.apply_segment(
            2,
            TrajectorySegment {
                start_time: EventTime::from_millis(0),
                start_pos: start,
                vel,
                revision: 1,
            },
        );

        // At t = 1000ms, target is at x = 10_000mm.
        assert_eq!(
            timeline.sample_entity(2, EventTime::from_millis(1000)),
            Some(PosMm::new(10_000, 0, 10_000))
        );

        // Shooter fires at judged=1000ms with a rewound view_time=850ms (within 200ms cap).
        let clamped_ok = clamp_view_time(
            EventTime::from_millis(1000),
            ViewTime::from_millis(850),
            &cfg,
        );
        assert_eq!(clamped_ok, ViewTime::from_millis(850));
        let rewound_pos = timeline.sample_entity_at_view(2, clamped_ok).unwrap();
        assert_eq!(rewound_pos, PosMm::new(8_500, 0, 10_000));

        // Shooter at (8_500, 0, 0) aiming straight along +Z hits the rewound target.
        assert!(EtasTimeline::capsule_hit_test_mm(
            PosMm::new(8_500, 0, 0),
            [0, 0, 1_000],
            rewound_pos,
            500
        ));
        // Aiming at x=0 misses.
        assert!(!EtasTimeline::capsule_hit_test_mm(
            PosMm::new(0, 0, 0),
            [0, 0, 1_000],
            rewound_pos,
            500
        ));

        // View time older than 200ms cap is clamped to 800ms.
        let clamped_cap = clamp_view_time(
            EventTime::from_millis(1000),
            ViewTime::from_millis(500),
            &cfg,
        );
        assert_eq!(clamped_cap, ViewTime::from_millis(800));
    }

    #[test]
    fn test_causal_order_tie_breaking_and_trade_window_voiding() {
        let mut engine = EtasServerEngine::new(EtasTimingConfig::STARTING);
        engine.spawn_entity(1, EventTime::from_millis(0), PosMm::new(0, 0, 0), VelMmS::default());
        engine.spawn_entity(2, EventTime::from_millis(0), PosMm::new(0, 0, 10_000), VelMmS::default());

        // Both clients fire at the exact same judged_time (50ms).
        // Client 1 < Client 2 in canonical (J, client_id, seq) order, so Client 1 shoots first
        // and voids Client 2 when trade_window == 0.
        let pkt_client2 = EtasInputPacket {
            client_id: 2,
            entity_id: 2,
            seq: 1,
            claimed_time: ClaimedTime::from_millis(50),
            action: EtasClientAction::Fire {
                view_time: ViewTime::from_millis(50),
                target_entity: 1,
                aim_dir_mm: [0, 0, -1_000],
            },
        };
        let pkt_client1 = EtasInputPacket {
            client_id: 1,
            entity_id: 1,
            seq: 1,
            claimed_time: ClaimedTime::from_millis(50),
            action: EtasClientAction::Fire {
                view_time: ViewTime::from_millis(50),
                target_entity: 2,
                aim_dir_mm: [0, 0, 1_000],
            },
        };

        // Ingest client 2 first to prove arrival order does not affect causal resolution.
        engine.ingest_packet(WireTime::from_millis(51), pkt_client2);
        engine.ingest_packet(WireTime::from_millis(51), pkt_client1);

        let records = engine.resolve_up_to(EventTime::from_millis(60));
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].key.client_id, 1);
        assert!(records[0].applied);
        assert_eq!(records[0].hit_target, Some(2));
        assert_eq!(records[1].key.client_id, 2);
        assert!(!records[1].applied);
        assert_eq!(records[1].hit_target, None);

        // Verify was_void_before with a 5ms trade window allows simultaneous trades.
        assert!(was_void_before(
            EventTime::from_millis(50),
            EventTime::from_millis(50),
            Nanos::new(0)
        ));
        assert!(!was_void_before(
            EventTime::from_millis(50),
            EventTime::from_millis(52),
            Nanos::from_millis(5)
        ));
        assert!(was_void_before(
            EventTime::from_millis(50),
            EventTime::from_millis(55),
            Nanos::from_millis(5)
        ));
    }

    #[test]
    fn test_decision_log_ring_buffer_bounds_memory_and_preserves_determinism() {
        let mut log_a = EtasDecisionLog::with_capacity(8);
        let mut log_b = EtasDecisionLog::with_capacity(8);
        for i in 0..32u32 {
            let rec = EtasDecisionRecord {
                key: EtasDecisionKey {
                    judged_time: EventTime::from_millis(i64::from(i) * 10),
                    client_id: 1,
                    seq: i,
                },
                entity_id: 10,
                applied: true,
                hit_target: None,
                result_pos: PosMm::new(i64::from(i) * 100, 0, 0),
            };
            log_a.push(rec);
            log_b.push(rec);
        }
        assert_eq!(log_a.len(), 8);
        assert_eq!(log_a.total_recorded(), 32);
        assert_eq!(log_a.replay_digest_hex(), log_b.replay_digest_hex());
        assert_eq!(log_a.replay_digest_hex().len(), 64);
    }

    #[test]
    fn test_decision_log_replay_digest_bit_exact() {
        let packets = [
            (
                WireTime::from_millis(12),
                EtasInputPacket {
                    client_id: 1,
                    entity_id: 10,
                    seq: 1,
                    claimed_time: ClaimedTime::from_millis(10),
                    action: EtasClientAction::Move {
                        vel: VelMmS::new(2_000, 0, 0),
                    },
                },
            ),
            (
                WireTime::from_millis(22),
                EtasInputPacket {
                    client_id: 2,
                    entity_id: 20,
                    seq: 1,
                    claimed_time: ClaimedTime::from_millis(20),
                    action: EtasClientAction::WorldEdit {
                        cell_hilbert: 1234,
                        delta_mm: -250,
                    },
                },
            ),
            (
                WireTime::from_millis(32),
                EtasInputPacket {
                    client_id: 1,
                    entity_id: 10,
                    seq: 2,
                    claimed_time: ClaimedTime::from_millis(30),
                    action: EtasClientAction::Move {
                        vel: VelMmS::new(0, 1_500, 0),
                    },
                },
            ),
        ];

        let mut engine_a = EtasServerEngine::default();
        let mut engine_b = EtasServerEngine::default();
        for e in [&mut engine_a, &mut engine_b] {
            e.spawn_entity(10, EventTime::from_millis(0), PosMm::default(), VelMmS::default());
            e.spawn_entity(20, EventTime::from_millis(0), PosMm::default(), VelMmS::default());
        }

        // Feed forward into engine_a and reverse into engine_b.
        for &(arrival, pkt) in &packets {
            engine_a.ingest_packet(arrival, pkt);
        }
        for &(arrival, pkt) in packets.iter().rev() {
            engine_b.ingest_packet(arrival, pkt);
        }

        engine_a.resolve_up_to(EventTime::from_millis(100));
        engine_b.resolve_up_to(EventTime::from_millis(100));

        let digest_a = engine_a.decision_log.replay_digest_hex();
        let digest_b = engine_b.decision_log.replay_digest_hex();
        assert_eq!(digest_a.len(), 64);
        assert_eq!(digest_a, digest_b);
        assert_eq!(engine_a.world_edits.get(&1234), Some(&-250));
    }

    #[test]
    fn test_shard_machine_verdict_and_handoff() {
        let shard_a = EtasShardId(1);
        let shard_b = EtasShardId(2);
        let mut mach_a = EtasShardMachine::new(shard_a);
        let mut mach_b = EtasShardMachine::new(shard_b);

        mach_a.add_entity(42, PosMm::new(1_000, 0, 0), VelMmS::new(500, 0, 0));
        mach_a.advance_peer_frontier(shard_b, EventTime::from_millis(100));
        mach_a.advance_peer_frontier(EtasShardId(3), EventTime::from_millis(80));
        assert_eq!(
            mach_a.scoped_frontier(&[shard_b, EtasShardId(3)]),
            Some(EventTime::from_millis(80))
        );

        let key = EtasDecisionKey {
            judged_time: EventTime::from_millis(50),
            client_id: 7,
            seq: 1,
        };
        mach_a
            .propose_candidate(EtasShardCandidate {
                key,
                source_shard: shard_b,
                target_entity: 42,
                target_shard: shard_a,
            })
            .unwrap();
        assert_eq!(
            mach_a.resolve_verdict(key, Nanos::new(0)).unwrap(),
            EtasVerdict::Committed
        );
        // Re-resolving same key is idempotent.
        assert_eq!(
            mach_a.resolve_verdict(key, Nanos::new(0)).unwrap(),
            EtasVerdict::Committed
        );

        // Handoff entity 42 from shard_a to shard_b at epoch 1.
        let handoff = EtasEntityHandoff {
            entity_id: 42,
            from_shard: shard_a,
            to_shard: shard_b,
            epoch: EtasEpoch(1),
            pos: PosMm::new(2_000, 0, 0),
            vel: VelMmS::new(500, 0, 0),
        };
        mach_a.commit_handoff(handoff).unwrap();
        mach_b.commit_handoff(handoff).unwrap();
        assert!(!mach_a.owned_entities.contains(&42));
        assert!(mach_b.owned_entities.contains(&42));
        assert_eq!(mach_b.epoch, EtasEpoch(1));

        // Stale epoch handoff rejected by destination shard.
        assert!(mach_b.commit_handoff(handoff).is_err());

        // Candidate targeting entity 42 on shard_a after handoff resolves Void.
        let late_key = EtasDecisionKey {
            judged_time: EventTime::from_millis(90),
            client_id: 7,
            seq: 2,
        };
        mach_a
            .propose_candidate(EtasShardCandidate {
                key: late_key,
                source_shard: shard_b,
                target_entity: 42,
                target_shard: shard_a,
            })
            .unwrap();
        assert_eq!(
            mach_a.resolve_verdict(late_key, Nanos::new(0)).unwrap(),
            EtasVerdict::Void
        );
    }

    #[test]
    fn test_hilbert_round_trip_and_zone_table() {
        for order in 0u8..=4 {
            let n = 1u32 << order;
            let mut seen = BTreeSet::new();
            for i in 0..n {
                for j in 0..n {
                    let h = face_ij_to_hilbert(order, i, j);
                    assert!(seen.insert(h), "duplicate hilbert index {h} at order {order}");
                    assert_eq!(hilbert_to_face_ij(order, h), (i, j));
                }
            }
            assert_eq!(seen.len(), (n as usize) * (n as usize));
        }

        // High-order spot check.
        let h_hi = face_ij_to_hilbert(16, 42_123, 19_876);
        assert_eq!(hilbert_to_face_ij(16, h_hi), (42_123, 19_876));

        // 6-face zone table zero-alloc binary search lookup.
        let mut table = EtasZoneTable::new();
        table
            .insert(EtasZoneEntry {
                face: 2,
                start_hilbert: 100,
                end_hilbert_exclusive: 200,
                shard_id: EtasShardId(12),
                zone_tag: "canyon-north".to_string(),
            })
            .unwrap();
        table
            .insert(EtasZoneEntry {
                face: 0,
                start_hilbert: 0,
                end_hilbert_exclusive: 64,
                shard_id: EtasShardId(1),
                zone_tag: "polar-alpha".to_string(),
            })
            .unwrap();
        table
            .insert(EtasZoneEntry {
                face: 2,
                start_hilbert: 0,
                end_hilbert_exclusive: 100,
                shard_id: EtasShardId(11),
                zone_tag: "canyon-south".to_string(),
            })
            .unwrap();

        let c1 = EtasCellId::new(2, 5, 150).unwrap();
        assert_eq!(table.lookup(c1), Some((EtasShardId(12), "canyon-north")));
        let c2 = EtasCellId::new(2, 5, 50).unwrap();
        assert_eq!(table.lookup(c2), Some((EtasShardId(11), "canyon-south")));
        let c_miss = EtasCellId::new(2, 5, 250).unwrap();
        assert_eq!(table.lookup(c_miss), None);
        assert!(EtasCellId::new(6, 1, 0).is_err());
    }

    #[test]
    fn test_custody_ledger_idempotent_transfers() {
        let mut ledger = EtasCustodyLedger::new();
        ledger.register_item(9001, EtasCustodian::WorldService);
        assert_eq!(ledger.owner_of(9001), Some(EtasCustodian::WorldService));

        let mv1 = EtasCustodyMove {
            key: EtasDecisionKey {
                judged_time: EventTime::from_millis(10),
                client_id: 0,
                seq: 1,
            },
            item_id: 9001,
            from: EtasCustodian::WorldService,
            to: EtasCustodian::Shard(EtasShardId(3)),
        };
        assert_eq!(ledger.apply_move(mv1), EtasMoveOutcome::Applied);
        assert_eq!(
            ledger.owner_of(9001),
            Some(EtasCustodian::Shard(EtasShardId(3)))
        );

        // Replaying the exact same key is idempotent.
        assert_eq!(ledger.apply_move(mv1), EtasMoveOutcome::DuplicateIdempotent);

        // Different key claiming wrong `from` custodian is rejected.
        let bad_mv = EtasCustodyMove {
            key: EtasDecisionKey {
                judged_time: EventTime::from_millis(15),
                client_id: 5,
                seq: 2,
            },
            item_id: 9001,
            from: EtasCustodian::Player(5),
            to: EtasCustodian::Player(6),
        };
        assert_eq!(ledger.apply_move(bad_mv), EtasMoveOutcome::RejectedWrongOwner);

        // Valid transfer from Shard(3) to Player(5).
        let mv2 = EtasCustodyMove {
            key: EtasDecisionKey {
                judged_time: EventTime::from_millis(20),
                client_id: 5,
                seq: 3,
            },
            item_id: 9001,
            from: EtasCustodian::Shard(EtasShardId(3)),
            to: EtasCustodian::Player(5),
        };
        assert_eq!(ledger.apply_move(mv2), EtasMoveOutcome::Applied);
        assert_eq!(ledger.owner_of(9001), Some(EtasCustodian::Player(5)));
    }

    #[test]
    fn test_timeline_prune_bounds_segments_and_preserves_recent_samples() {
        let mut tl = EtasTimeline::new();
        for tick in 0..1_000i64 {
            let t = EventTime::from_millis(tick * 16);
            tl.apply_segment(
                1,
                TrajectorySegment {
                    start_time: t,
                    start_pos: PosMm::new(tick * 100, 0, 0),
                    vel: VelMmS::new(6_250, 0, 0),
                    revision: tick as u32 + 1,
                },
            );
            tl.prune_older_than(EventTime::new(t.get().saturating_sub(ETAS_REWIND_CAP_NS)));
        }
        assert!(
            tl.total_segments() <= 20,
            "pruned timeline should hold only the rewind window, got {}",
            tl.total_segments()
        );
        let latest_t = EventTime::from_millis(999 * 16);
        assert!(tl.sample_entity(1, latest_t).is_some());
        assert!(tl
            .sample_entity(1, EventTime::new(latest_t.get() - ETAS_REWIND_CAP_NS))
            .is_some());
    }
}
