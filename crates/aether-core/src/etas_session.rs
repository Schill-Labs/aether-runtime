//! ETAS Protocol v12 live session, encrypted handshake, reliable/unreliable channels,
//! whole-game-state replication, `lz4_flex` late join, listen/dedicated server, client
//! prediction/reconciliation, and single runtime hook (`EtasRuntimeHook`).
//!
//! All live multiplayer traffic uses ETAS v12 wire framing (`magic = "ETAS"`, `version = 12`):
//! - 3-way X25519 + HKDF-SHA256 + ChaCha20-Poly1305 AEAD handshake (RustCrypto crates)
//! - Clean rejection of ETAS v11 peers and unauthenticated/tampered/replayed datagrams
//! - Integrates `EtasServerEngine` (4 ms judging window, 200 ms rewind cap, integer-mm
//!   `EtasTimeline`, causal `EtasDecisionLog` SHA-256 replay digests) with full game-state
//!   replication (`ReplicatedWorldState`, `lz4_flex` columnar snapshots, relevancy & priority)

use crate::etas_net::{
    ClaimedTime, EtasClientAction, EtasInputPacket, EtasServerEngine, EtasTimingConfig, EventTime,
    PosMm, VelMmS, ViewTime, WireTime, ETAS_PROTOCOL_VERSION, ETAS_REWIND_CAP_NS,
};
use crate::net_crypto::{
    ct_eq, hmac_sha256, random_bytes_32, random_u64, sha256_transcript, truncate_utf8,
    x25519_diffie_hellman, x25519_public_key, CryptoError, ServerIdentityKey, SessionCipher,
    SessionSecret, SessionToken, TOKEN_ROLE_PRIVILEGED,
};
use crate::net_replication::{
    meters_to_mm, mm_to_meters, read_actor, step_player_kinematics, step_vehicle_kinematics,
    write_actor, ActorDelta, ClientRpc, CustomComponentEntry, LagCompHistory, PlayerInputCmd,
    RelevancyScheduler, ReplicatedActor, ReplicatedInventory, ReplicatedWorldState,
    ReplicationCandidate, ServerEvent, WorldObjectOp, WorldObjectRecord, WORLD_OBJ_FLAG_ALIVE,
    WORLD_OBJ_FLAG_DAMAGED,
};
use crate::net_sim::{
    BandwidthStats, EtasTransport, EtasTransportEvent, InMemoryNetwork, InMemoryTransport, PeerId,
    TransportChannelHint, UdpTransport,
};
use crate::weather::WeatherPreset;
use crate::world_doc::{EntityId, MeshRef, UnifiedScene, WeatherState};
use glam::Vec3;
use std::collections::{
    hash_map::{Entry, OccupiedEntry},
    BTreeMap, BTreeSet, HashMap, HashSet, VecDeque,
};
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ETAS_WIRE_MAGIC: [u8; 4] = *b"ETAS";
/// Maximum outer UDP datagram size (safe under standard 1280-byte IPv6/WAN MTU).
pub const ETAS_MAX_MTU: usize = 1200;
/// Maximum payload bytes per chunk in `lz4_flex`-compressed late-join snapshots.
pub const ETAS_SNAPSHOT_CHUNK_BYTES: usize = 920;

const PKT_KIND_CLIENT_HELLO: u8 = 0x01;
const PKT_KIND_SERVER_CHALLENGE: u8 = 0x02;
const PKT_KIND_ENCRYPTED: u8 = 0x03;
const PKT_KIND_COOKIE_RETRY: u8 = 0x04;

/// Minimum wire length for `EtasHelloPacket` so server replies (`CookieRetry` = 73 B,
/// `Challenge` = 177 B) are always strictly smaller than client hellos (<= 1.0x amplification).
const MIN_HELLO_WIRE_LEN: usize = 180;
const MAX_PENDING_HANDSHAKES: usize = 64;
const MAX_PENDING_HANDSHAKES_PER_SOURCE: usize = 2;
const MAX_SEEN_HELLOS: usize = 256;
const RELIABLE_RECV_WINDOW: u32 = 128;
const MAX_ORDERED_SEND_QUEUE: usize = 512;
const MAX_BULK_SEND_QUEUE: usize = 2_048;
const MAX_BUFFERED_EVENTS: usize = 512;
const MAX_TICK_SAMPLES: usize = 1_024;
const MAX_CLIENT_PENDING_INPUTS: usize = 8;
const MAX_INPUT_BURST: u8 = 3;
const MAX_INPUTS_PER_SINGLE_TICK: u8 = 2;
const MAX_RPC_BURST: u16 = 64;
const RPC_REFILL_PER_TICK: u16 = 2;
const MAX_REJECTED_RPC_STRIKES: u16 = 256;
const MAX_CUSTOM_COMPONENT_BYTES: usize = 1_024;
const MAX_FIRE_ORIGIN_TOLERANCE_M: f32 = 2.5;
const DEFAULT_MAX_WORLD_OBJECTS_PER_CLIENT: usize = 512;
const DEFAULT_MAX_WORLD_OBJECTS_TOTAL: usize = 50_000;
const WORLD_BOUNDS_MM: i32 = 10_000_000; // +/- 10 km
const AUTH_HANDSHAKE_TIMEOUT_MS: u64 = 1_500;
const ACTOR_TORSO_HEIGHT_MM: i64 = 1_200;
const ETAS_SERVER_HIT_RADIUS_MM: i64 = 900;

/// Authentication mode for ETAS v12 sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtasAuthMode {
    /// Friends co-op: peers share an ephemeral room `session_key`; server also binds its static
    /// X25519 key into HKDF, and clients may optionally pin `expected_server_pub`.
    FriendsCoopSharedKey,
    /// Public matchmaking / dedicated server: client pins the server's static X25519 public key
    /// (distributed by the matchmaking ticket). Shared `session_key` may still be used or zeroed.
    PublicMatchmakingPinnedServer,
}

const RELIABLE_WINDOW: usize = 48;
const DEFAULT_RTO_MS: f32 = 110.0;
const HEARTBEAT_INTERVAL_MS: u64 = 1000;
const PEER_TIMEOUT_MS: u64 = 15_000;
const TOKEN_TTL_S: u64 = 3_600;

/// Logical channel carried inside an encrypted ETAS v12 datagram.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtasChannel {
    Unreliable = 0,
    ReliableOrdered = 1,
    ReliableBulk = 2,
    Control = 3,
}

impl EtasChannel {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Unreliable),
            1 => Some(Self::ReliableOrdered),
            2 => Some(Self::ReliableBulk),
            3 => Some(Self::Control),
            _ => None,
        }
    }
}

fn unix_now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// ============================================================================
// 1. ETAS v12 Handshake Packets (Pre-Cipher, Authenticated by session_key)
// ============================================================================

/// Pre-cipher ClientHello. Never carries `resume_token` in plaintext — resume tokens travel
/// exclusively inside the ChaCha20-Poly1305 encrypted `MSG_CLIENT_AUTH` frame.
#[derive(Clone, Debug)]
struct EtasHelloPacket {
    protocol_version: u32,
    client_nonce: [u8; 32],
    client_eph_pub: [u8; 32],
    cookie: [u8; 32],
    player_name: String,
}

impl EtasHelloPacket {
    fn mac_body(&self) -> Vec<u8> {
        // Truncate player_name on a valid UTF-8 character boundary BEFORE computing the MAC.
        let name_str = truncate_utf8(&self.player_name, 48);
        let name_bytes = name_str.as_bytes();
        let raw_len = 4 + 4 + 1 + 32 + 32 + 32 + 2 + name_bytes.len();
        let target_body_len = (MIN_HELLO_WIRE_LEN - 32).max(raw_len);
        let mut out = Vec::with_capacity(target_body_len + 32);
        out.extend_from_slice(&ETAS_WIRE_MAGIC);
        out.extend_from_slice(&self.protocol_version.to_le_bytes());
        out.push(PKT_KIND_CLIENT_HELLO);
        out.extend_from_slice(&self.client_nonce);
        out.extend_from_slice(&self.client_eph_pub);
        out.extend_from_slice(&self.cookie);
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(name_bytes);
        // Zero-pad to guarantee hello >= MIN_HELLO_WIRE_LEN (prevents amplification).
        if out.len() < target_body_len {
            out.resize(target_body_len, 0u8);
        }
        out
    }

    fn encode(&self, session_key: &[u8; 32]) -> Vec<u8> {
        let mut body = self.mac_body();
        let mac = hmac_sha256(session_key, &body);
        body.extend_from_slice(&mac);
        body
    }

    fn decode_and_verify(bytes: &[u8], session_key: &[u8; 32]) -> Result<Self, &'static str> {
        if bytes.len() < MIN_HELLO_WIRE_LEN {
            return Err("EtasHello too short");
        }
        if bytes[0..4] != ETAS_WIRE_MAGIC || bytes[8] != PKT_KIND_CLIENT_HELLO {
            return Err("invalid EtasHello header");
        }
        let body_end = bytes.len() - 32;
        let expected_mac = hmac_sha256(session_key, &bytes[..body_end]);
        if !ct_eq(&expected_mac, &bytes[body_end..]) {
            return Err("EtasHello HMAC mismatch");
        }
        let protocol_version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let mut pos = 9;
        let mut client_nonce = [0u8; 32];
        client_nonce.copy_from_slice(&bytes[pos..pos + 32]);
        pos += 32;
        let mut client_eph_pub = [0u8; 32];
        client_eph_pub.copy_from_slice(&bytes[pos..pos + 32]);
        pos += 32;
        let mut cookie = [0u8; 32];
        cookie.copy_from_slice(&bytes[pos..pos + 32]);
        pos += 32;
        let name_len = usize::from(u16::from_le_bytes([bytes[pos], bytes[pos + 1]]));
        pos += 2;
        if name_len > 48 || pos + name_len > body_end {
            return Err("EtasHello invalid name length");
        }
        let player_name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .map_err(|_| "invalid utf-8 player_name")?
            .to_string();
        Ok(Self {
            protocol_version,
            client_nonce,
            client_eph_pub,
            cookie,
            player_name,
        })
    }
}

/// Build a raw ETAS ClientHello packet with a caller-chosen `protocol_version` (used to test v11 rejection & DoS).
pub fn encode_etas_hello_with_version(
    protocol_version: u32,
    session_key: &[u8; 32],
    player_name: &str,
) -> Vec<u8> {
    let hello = EtasHelloPacket {
        protocol_version,
        client_nonce: random_bytes_32(),
        client_eph_pub: x25519_public_key(&random_bytes_32()),
        cookie: [0u8; 32],
        player_name: player_name.to_string(),
    };
    hello.encode(session_key)
}

/// Build a raw ETAS v12 ClientHello packet with caller-specified `client_nonce` and `cookie`
/// (used to test stateless cookie retry and byte-for-byte hello replay rejection).
pub fn encode_etas_hello_with_cookie(
    session_key: &[u8; 32],
    client_nonce: [u8; 32],
    cookie: [u8; 32],
    player_name: &str,
) -> Vec<u8> {
    let hello = EtasHelloPacket {
        protocol_version: ETAS_PROTOCOL_VERSION,
        client_nonce,
        client_eph_pub: x25519_public_key(&random_bytes_32()),
        cookie,
        player_name: player_name.to_string(),
    };
    hello.encode(session_key)
}

/// Stateless 73-byte retry packet returned before any X25519 work or server state allocation.
/// Strictly smaller than `EtasHelloPacket` (>= 180 bytes) to prevent UDP amplification.
#[derive(Clone, Debug)]
struct EtasCookieRetryPacket {
    client_nonce: [u8; 32],
    cookie: [u8; 32],
}

impl EtasCookieRetryPacket {
    const WIRE_LEN: usize = 9 + 32 + 32; // 73 bytes

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::WIRE_LEN);
        out.extend_from_slice(&ETAS_WIRE_MAGIC);
        out.extend_from_slice(&ETAS_PROTOCOL_VERSION.to_le_bytes());
        out.push(PKT_KIND_COOKIE_RETRY);
        out.extend_from_slice(&self.client_nonce);
        out.extend_from_slice(&self.cookie);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != Self::WIRE_LEN {
            return Err("EtasCookieRetry bad length");
        }
        if bytes[0..4] != ETAS_WIRE_MAGIC || bytes[8] != PKT_KIND_COOKIE_RETRY {
            return Err("invalid EtasCookieRetry header");
        }
        let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if ver != ETAS_PROTOCOL_VERSION {
            return Err("EtasCookieRetry version mismatch");
        }
        let mut client_nonce = [0u8; 32];
        client_nonce.copy_from_slice(&bytes[9..41]);
        let mut cookie = [0u8; 32];
        cookie.copy_from_slice(&bytes[41..73]);
        Ok(Self {
            client_nonce,
            cookie,
        })
    }
}

#[derive(Clone, Debug)]
struct EtasChallengePacket {
    server_nonce: [u8; 32],
    server_eph_pub: [u8; 32],
    server_static_pub: [u8; 32],
    cookie: [u8; 32],
    session_id: u64,
}

impl EtasChallengePacket {
    const EXPECTED_LEN: usize = 9 + 32 + 32 + 32 + 32 + 8 + 32; // 177 bytes (< MIN_HELLO_WIRE_LEN = 180)

    fn encode(&self, session_key: &[u8; 32], client_nonce: &[u8; 32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::EXPECTED_LEN);
        out.extend_from_slice(&ETAS_WIRE_MAGIC);
        out.extend_from_slice(&ETAS_PROTOCOL_VERSION.to_le_bytes());
        out.push(PKT_KIND_SERVER_CHALLENGE);
        out.extend_from_slice(&self.server_nonce);
        out.extend_from_slice(&self.server_eph_pub);
        out.extend_from_slice(&self.server_static_pub);
        out.extend_from_slice(&self.cookie);
        out.extend_from_slice(&self.session_id.to_le_bytes());

        let mut mac_input = Vec::with_capacity(out.len() + 32);
        mac_input.extend_from_slice(&out);
        mac_input.extend_from_slice(client_nonce);
        let mac = hmac_sha256(session_key, &mac_input);
        out.extend_from_slice(&mac);
        out
    }

    fn decode_and_verify(
        bytes: &[u8],
        session_key: &[u8; 32],
        client_nonce: &[u8; 32],
    ) -> Result<Self, &'static str> {
        if bytes.len() != Self::EXPECTED_LEN {
            return Err("EtasChallenge bad length");
        }
        if bytes[0..4] != ETAS_WIRE_MAGIC || bytes[8] != PKT_KIND_SERVER_CHALLENGE {
            return Err("invalid EtasChallenge header");
        }
        let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if ver != ETAS_PROTOCOL_VERSION {
            return Err("EtasChallenge protocol version mismatch");
        }
        let body_end = Self::EXPECTED_LEN - 32;
        let mut mac_input = Vec::with_capacity(body_end + 32);
        mac_input.extend_from_slice(&bytes[..body_end]);
        mac_input.extend_from_slice(client_nonce);
        let expected_mac = hmac_sha256(session_key, &mac_input);
        if !ct_eq(&expected_mac, &bytes[body_end..]) {
            return Err("EtasChallenge HMAC mismatch");
        }
        let mut server_nonce = [0u8; 32];
        server_nonce.copy_from_slice(&bytes[9..41]);
        let mut server_eph_pub = [0u8; 32];
        server_eph_pub.copy_from_slice(&bytes[41..73]);
        let mut server_static_pub = [0u8; 32];
        server_static_pub.copy_from_slice(&bytes[73..105]);
        let mut cookie = [0u8; 32];
        cookie.copy_from_slice(&bytes[105..137]);
        let session_id = u64::from_le_bytes(bytes[137..145].try_into().unwrap());
        Ok(Self {
            server_nonce,
            server_eph_pub,
            server_static_pub,
            cookie,
            session_id,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HandshakeSource {
    Socket(SocketAddr),
    Peer(PeerId),
}

impl HandshakeSource {
    fn same_host(self, other: Self) -> bool {
        match (self, other) {
            (Self::Socket(a), Self::Socket(b)) => a.ip().to_canonical() == b.ip().to_canonical(),
            _ => self == other,
        }
    }
}

fn compute_retry_cookie(
    cookie_secret: &[u8; 32],
    source: HandshakeSource,
    client_nonce: &[u8; 32],
    time_bucket_30s: u64,
) -> [u8; 32] {
    let mut data = Vec::with_capacity(96);
    data.extend_from_slice(b"aether-etas-v12-retry-cookie");
    match source {
        HandshakeSource::Socket(SocketAddr::V4(addr)) => {
            data.push(4);
            data.extend_from_slice(&addr.ip().octets());
            data.extend_from_slice(&addr.port().to_be_bytes());
        }
        HandshakeSource::Socket(SocketAddr::V6(addr)) => {
            data.push(6);
            data.extend_from_slice(&addr.ip().octets());
            data.extend_from_slice(&addr.port().to_be_bytes());
            data.extend_from_slice(&addr.scope_id().to_be_bytes());
        }
        HandshakeSource::Peer(peer) => {
            data.push(0);
            data.extend_from_slice(&peer.0.to_le_bytes());
        }
    }
    data.extend_from_slice(client_nonce);
    data.extend_from_slice(&time_bucket_30s.to_le_bytes());
    hmac_sha256(cookie_secret, &data)
}

fn verify_retry_cookie(
    cookie_secret: &[u8; 32],
    source: HandshakeSource,
    client_nonce: &[u8; 32],
    presented: &[u8; 32],
) -> bool {
    let bucket = unix_now_s() / 30;
    let cur = compute_retry_cookie(cookie_secret, source, client_nonce, bucket);
    let prev = compute_retry_cookie(
        cookie_secret,
        source,
        client_nonce,
        bucket.saturating_sub(1),
    );
    ct_eq(presented, &cur) || ct_eq(presented, &prev)
}

fn compute_cookie(
    cookie_secret: &[u8; 32],
    peer: PeerId,
    client_nonce: &[u8; 32],
    server_nonce: &[u8; 32],
    session_id: u64,
) -> [u8; 32] {
    let mut data = Vec::with_capacity(128);
    data.extend_from_slice(b"aether-etas-v12-cookie");
    data.extend_from_slice(&peer.0.to_le_bytes());
    data.extend_from_slice(client_nonce);
    data.extend_from_slice(server_nonce);
    data.extend_from_slice(&session_id.to_le_bytes());
    hmac_sha256(cookie_secret, &data)
}

// ============================================================================
// 2. Encrypted Inner Framing (Cumulative ACK + 64-bit Forward SACK + Fast Retransmit)
// ============================================================================

#[derive(Clone, Debug)]
struct InnerFrame {
    channel: EtasChannel,
    reliable_seq: u32,
    ack_ordered: u32,
    ack_ordered_bits: u64,
    ack_bulk: u32,
    ack_bulk_bits: u64,
    payload: Vec<u8>,
}

const INNER_HDR_LEN: usize = 1 + 4 + 4 + 8 + 4 + 8; // 29 bytes

impl InnerFrame {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(INNER_HDR_LEN + self.payload.len());
        out.push(self.channel as u8);
        out.extend_from_slice(&self.reliable_seq.to_le_bytes());
        out.extend_from_slice(&self.ack_ordered.to_le_bytes());
        out.extend_from_slice(&self.ack_ordered_bits.to_le_bytes());
        out.extend_from_slice(&self.ack_bulk.to_le_bytes());
        out.extend_from_slice(&self.ack_bulk_bits.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < INNER_HDR_LEN {
            return Err("inner frame too short");
        }
        let channel = EtasChannel::from_u8(bytes[0]).ok_or("unknown EtasChannel")?;
        let reliable_seq = u32::from_le_bytes(bytes[1..5].try_into().unwrap());
        let ack_ordered = u32::from_le_bytes(bytes[5..9].try_into().unwrap());
        let ack_ordered_bits = u64::from_le_bytes(bytes[9..17].try_into().unwrap());
        let ack_bulk = u32::from_le_bytes(bytes[17..21].try_into().unwrap());
        let ack_bulk_bits = u64::from_le_bytes(bytes[21..29].try_into().unwrap());
        Ok(Self {
            channel,
            reliable_seq,
            ack_ordered,
            ack_ordered_bits,
            ack_bulk,
            ack_bulk_bits,
            payload: bytes[INNER_HDR_LEN..].to_vec(),
        })
    }
}

fn wrap_encrypted_packet(session_id: u64, packet_nonce: u64, ct: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 + 1 + 8 + 8 + ct.len());
    out.extend_from_slice(&ETAS_WIRE_MAGIC);
    out.extend_from_slice(&ETAS_PROTOCOL_VERSION.to_le_bytes());
    out.push(PKT_KIND_ENCRYPTED);
    out.extend_from_slice(&session_id.to_le_bytes());
    out.extend_from_slice(&packet_nonce.to_le_bytes());
    out.extend_from_slice(ct);
    out
}

fn unwrap_encrypted_packet(bytes: &[u8]) -> Result<(u64, u64, &[u8]), &'static str> {
    if bytes.len() < 25 + 16 {
        return Err("encrypted ETAS packet too short");
    }
    if bytes[0..4] != ETAS_WIRE_MAGIC || bytes[8] != PKT_KIND_ENCRYPTED {
        return Err("invalid encrypted ETAS header");
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if ver != ETAS_PROTOCOL_VERSION {
        return Err("encrypted ETAS version mismatch");
    }
    let session_id = u64::from_le_bytes(bytes[9..17].try_into().unwrap());
    let packet_nonce = u64::from_le_bytes(bytes[17..25].try_into().unwrap());
    Ok((session_id, packet_nonce, &bytes[25..]))
}

#[derive(Clone, Debug)]
struct InFlightReliable {
    seq: u32,
    payload: Vec<u8>,
    first_sent: Instant,
    last_sent: Instant,
    retries: u32,
}

#[derive(Debug)]
struct ReliableChannelState {
    next_send_seq: u32,
    send_queue: VecDeque<Vec<u8>>,
    in_flight: BTreeMap<u32, InFlightReliable>,
    next_recv_seq: u32,
    reorder_buf: BTreeMap<u32, Vec<u8>>,
    dirty_ack: bool,
    ordered_delivery: bool,
    seen_unordered: HashSet<u32>,
    highest_remote_sacked: u32,
}

impl ReliableChannelState {
    fn new(ordered_delivery: bool) -> Self {
        Self {
            next_send_seq: 1,
            send_queue: VecDeque::new(),
            in_flight: BTreeMap::new(),
            next_recv_seq: 1,
            reorder_buf: BTreeMap::new(),
            dirty_ack: false,
            ordered_delivery,
            seen_unordered: HashSet::new(),
            highest_remote_sacked: 0,
        }
    }

    fn enqueue(&mut self, payload: Vec<u8>) -> bool {
        let cap = if self.ordered_delivery {
            MAX_ORDERED_SEND_QUEUE
        } else {
            MAX_BULK_SEND_QUEUE
        };
        if self.send_queue.len() < cap {
            self.send_queue.push_back(payload);
            true
        } else {
            false
        }
    }

    fn has_pending(&self) -> bool {
        !self.send_queue.is_empty() || !self.in_flight.is_empty()
    }

    fn cumulative_ack(&self) -> u32 {
        self.next_recv_seq.saturating_sub(1)
    }

    fn forward_sack_bits(&self) -> u64 {
        let base = self.next_recv_seq;
        let mut bits = 0u64;
        if self.ordered_delivery {
            for &seq in self.reorder_buf.keys() {
                if seq >= base {
                    let off = seq - base;
                    if off < 64 {
                        bits |= 1u64 << off;
                    }
                }
            }
        } else {
            for &seq in &self.seen_unordered {
                if seq >= base {
                    let off = seq - base;
                    if off < 64 {
                        bits |= 1u64 << off;
                    }
                }
            }
        }
        bits
    }

    fn record_recv(&mut self, seq: u32, payload: Vec<u8>) -> Vec<Vec<u8>> {
        let mut delivered = Vec::new();
        if seq == 0 {
            return delivered;
        }
        self.dirty_ack = true;

        let max_seq = self.next_recv_seq.saturating_add(RELIABLE_RECV_WINDOW);
        if seq < self.next_recv_seq || seq >= max_seq {
            return delivered;
        }

        if !self.ordered_delivery {
            if self.seen_unordered.len() < RELIABLE_RECV_WINDOW as usize
                && self.seen_unordered.insert(seq)
            {
                delivered.push(payload);
                while self.seen_unordered.remove(&self.next_recv_seq) {
                    self.next_recv_seq += 1;
                }
            }
            return delivered;
        }

        if seq == self.next_recv_seq {
            delivered.push(payload);
            self.next_recv_seq += 1;
            while let Some(next_payload) = self.reorder_buf.remove(&self.next_recv_seq) {
                delivered.push(next_payload);
                self.next_recv_seq += 1;
            }
        } else if self.reorder_buf.len() < RELIABLE_RECV_WINDOW as usize {
            self.reorder_buf.entry(seq).or_insert(payload);
        }
        delivered
    }

    fn apply_sack(
        &mut self,
        cum_ack: u32,
        forward_bits: u64,
        srtt_ms: &mut f32,
        rtt_var_ms: &mut f32,
        rto_ms: &mut f32,
        has_rtt: &mut bool,
    ) {
        let mut highest = cum_ack;
        if forward_bits != 0 {
            let max_bit = 63 - forward_bits.leading_zeros();
            highest = cum_ack.saturating_add(max_bit + 1);
        }
        self.highest_remote_sacked = self.highest_remote_sacked.max(highest);

        if self.in_flight.is_empty() {
            return;
        }
        let acked_seqs: Vec<u32> = self
            .in_flight
            .keys()
            .copied()
            .filter(|&seq| {
                if seq <= cum_ack {
                    true
                } else {
                    let off = seq - cum_ack - 1;
                    off < 64 && (forward_bits & (1u64 << off)) != 0
                }
            })
            .collect();

        for seq in acked_seqs {
            if let Some(pkt) = self.in_flight.remove(&seq) {
                if pkt.retries == 0 {
                    let sample_ms = (pkt.first_sent.elapsed().as_secs_f32() * 1000.0).max(0.5);
                    if !*has_rtt {
                        *srtt_ms = sample_ms;
                        *rtt_var_ms = sample_ms * 0.5;
                        *has_rtt = true;
                    } else {
                        let err = (sample_ms - *srtt_ms).abs();
                        *rtt_var_ms = 0.75 * *rtt_var_ms + 0.25 * err;
                        *srtt_ms = 0.875 * *srtt_ms + 0.125 * sample_ms;
                    }
                    *rto_ms = (*srtt_ms + 4.0 * *rtt_var_ms).clamp(55.0, 900.0);
                }
            }
        }
    }
}

#[derive(Debug)]
struct EncryptedPeerLink {
    cipher: SessionCipher,
    ordered: ReliableChannelState,
    bulk: ReliableChannelState,
    srtt_ms: f32,
    rtt_var_ms: f32,
    rto_ms: f32,
    has_rtt: bool,
    last_heard: Instant,
    last_sent: Instant,
    retransmits: u64,
}

impl EncryptedPeerLink {
    fn new(cipher: SessionCipher) -> Self {
        let now = Instant::now();
        Self {
            cipher,
            ordered: ReliableChannelState::new(true),
            bulk: ReliableChannelState::new(false),
            srtt_ms: 0.0,
            rtt_var_ms: 0.0,
            rto_ms: DEFAULT_RTO_MS,
            has_rtt: false,
            last_heard: now,
            last_sent: now,
            retransmits: 0,
        }
    }

    fn send_frame<T: EtasTransport>(
        &mut self,
        transport: &mut T,
        to: PeerId,
        channel: EtasChannel,
        reliable_seq: u32,
        payload: Vec<u8>,
    ) -> Result<(), String> {
        let frame = InnerFrame {
            channel,
            reliable_seq,
            ack_ordered: self.ordered.cumulative_ack(),
            ack_ordered_bits: self.ordered.forward_sack_bits(),
            ack_bulk: self.bulk.cumulative_ack(),
            ack_bulk_bits: self.bulk.forward_sack_bits(),
            payload,
        };
        let encoded = frame.encode();
        let (nonce, ct) = self
            .cipher
            .seal_packet(ETAS_PROTOCOL_VERSION, &encoded)
            .map_err(|e| format!("cipher seal: {e}"))?;
        let wire = wrap_encrypted_packet(self.cipher.session_id(), nonce, &ct);
        let hint = match channel {
            EtasChannel::Unreliable => TransportChannelHint::Unreliable,
            EtasChannel::ReliableOrdered | EtasChannel::ReliableBulk => {
                TransportChannelHint::Reliable
            }
            EtasChannel::Control => TransportChannelHint::Control,
        };
        let _ = transport.send_datagram(to, hint, &wire);
        self.ordered.dirty_ack = false;
        self.bulk.dirty_ack = false;
        self.last_sent = Instant::now();
        Ok(())
    }

    fn send_unreliable<T: EtasTransport>(
        &mut self,
        transport: &mut T,
        to: PeerId,
        payload: Vec<u8>,
    ) -> Result<(), String> {
        self.send_frame(transport, to, EtasChannel::Unreliable, 0, payload)
    }

    fn queue_reliable_ordered(&mut self, payload: Vec<u8>) -> bool {
        self.ordered.enqueue(payload)
    }

    fn queue_reliable_bulk(&mut self, payload: Vec<u8>) -> bool {
        self.bulk.enqueue(payload)
    }

    fn has_pending_reliable(&self) -> bool {
        self.ordered.has_pending() || self.bulk.has_pending()
    }

    fn receive_encrypted(
        &mut self,
        packet_nonce: u64,
        ct: &[u8],
    ) -> Result<Vec<(EtasChannel, Vec<u8>)>, &'static str> {
        let plaintext = self
            .cipher
            .open_packet(ETAS_PROTOCOL_VERSION, packet_nonce, ct)
            .map_err(|_| "AEAD open or replay check failed")?;
        let frame = InnerFrame::decode(&plaintext)?;
        self.last_heard = Instant::now();

        self.ordered.apply_sack(
            frame.ack_ordered,
            frame.ack_ordered_bits,
            &mut self.srtt_ms,
            &mut self.rtt_var_ms,
            &mut self.rto_ms,
            &mut self.has_rtt,
        );
        self.bulk.apply_sack(
            frame.ack_bulk,
            frame.ack_bulk_bits,
            &mut self.srtt_ms,
            &mut self.rtt_var_ms,
            &mut self.rto_ms,
            &mut self.has_rtt,
        );

        let mut out = Vec::new();
        match frame.channel {
            EtasChannel::Unreliable => {
                if !frame.payload.is_empty() {
                    out.push((EtasChannel::Unreliable, frame.payload));
                }
            }
            EtasChannel::ReliableOrdered => {
                for p in self.ordered.record_recv(frame.reliable_seq, frame.payload) {
                    out.push((EtasChannel::ReliableOrdered, p));
                }
            }
            EtasChannel::ReliableBulk => {
                for p in self.bulk.record_recv(frame.reliable_seq, frame.payload) {
                    out.push((EtasChannel::ReliableBulk, p));
                }
            }
            EtasChannel::Control => {
                if !frame.payload.is_empty() {
                    out.push((EtasChannel::Control, frame.payload));
                }
            }
        }
        Ok(out)
    }

    fn pump_outgoing<T: EtasTransport>(&mut self, transport: &mut T, to: PeerId) {
        let now = Instant::now();
        let mut to_send: Vec<(EtasChannel, u32, Vec<u8>)> = Vec::new();

        while self.ordered.in_flight.len() < RELIABLE_WINDOW {
            let Some(payload) = self.ordered.send_queue.pop_front() else {
                break;
            };
            let seq = self.ordered.next_send_seq;
            self.ordered.next_send_seq += 1;
            self.ordered.in_flight.insert(
                seq,
                InFlightReliable {
                    seq,
                    payload: payload.clone(),
                    first_sent: now,
                    last_sent: now,
                    retries: 0,
                },
            );
            to_send.push((EtasChannel::ReliableOrdered, seq, payload));
        }

        while self.bulk.in_flight.len() < RELIABLE_WINDOW {
            let Some(payload) = self.bulk.send_queue.pop_front() else {
                break;
            };
            let seq = self.bulk.next_send_seq;
            self.bulk.next_send_seq += 1;
            self.bulk.in_flight.insert(
                seq,
                InFlightReliable {
                    seq,
                    payload: payload.clone(),
                    first_sent: now,
                    last_sent: now,
                    retries: 0,
                },
            );
            to_send.push((EtasChannel::ReliableBulk, seq, payload));
        }

        let base_rto = self.rto_ms.clamp(55.0, 500.0);
        let ord_hi = self.ordered.highest_remote_sacked;
        let blk_hi = self.bulk.highest_remote_sacked;

        for pkt in self.ordered.in_flight.values_mut() {
            let fast = pkt.seq < ord_hi && pkt.last_sent.elapsed() >= Duration::from_millis(25);
            let backoff = (base_rto * (1.0 + 0.4 * (pkt.retries.min(4) as f32))).min(700.0);
            let timed_out = pkt.last_sent.elapsed() >= Duration::from_secs_f32(backoff / 1000.0);
            if fast || timed_out {
                pkt.last_sent = now;
                pkt.retries = pkt.retries.saturating_add(1);
                self.retransmits = self.retransmits.saturating_add(1);
                to_send.push((EtasChannel::ReliableOrdered, pkt.seq, pkt.payload.clone()));
            }
        }

        for pkt in self.bulk.in_flight.values_mut() {
            let fast = pkt.seq < blk_hi && pkt.last_sent.elapsed() >= Duration::from_millis(25);
            let backoff = (base_rto * (1.0 + 0.4 * (pkt.retries.min(4) as f32))).min(700.0);
            let timed_out = pkt.last_sent.elapsed() >= Duration::from_secs_f32(backoff / 1000.0);
            if fast || timed_out {
                pkt.last_sent = now;
                pkt.retries = pkt.retries.saturating_add(1);
                self.retransmits = self.retransmits.saturating_add(1);
                to_send.push((EtasChannel::ReliableBulk, pkt.seq, pkt.payload.clone()));
            }
        }

        for (ch, seq, payload) in to_send {
            let _ = self.send_frame(transport, to, ch, seq, payload);
        }

        if self.ordered.dirty_ack
            || self.bulk.dirty_ack
            || self.last_sent.elapsed() >= Duration::from_millis(HEARTBEAT_INTERVAL_MS)
        {
            let _ = self.send_frame(transport, to, EtasChannel::Control, 0, Vec::new());
        }
    }
}

// ============================================================================
// 3. ETAS v12 Application Messages
// ============================================================================

const MSG_CLIENT_AUTH: u8 = 1;
const MSG_SERVER_WELCOME: u8 = 2;
const MSG_INPUT_CMD: u8 = 3;
const MSG_ACTOR_DELTA_SNAPSHOT: u8 = 4;
const MSG_CLIENT_RPC: u8 = 5;
const MSG_SERVER_EVENT: u8 = 6;
const MSG_SNAPSHOT_CHUNK: u8 = 7;
const MSG_SNAPSHOT_COMPLETE: u8 = 8;
const MSG_DISCONNECT: u8 = 9;

/// Reason carried by an authenticated server disconnect message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EtasDisconnectReason {
    Overflow = 1,
    RateLimit = 2,
    Timeout = 3,
    Kicked = 4,
    AuthFailed = 5,
}

impl EtasDisconnectReason {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Overflow),
            2 => Some(Self::RateLimit),
            3 => Some(Self::Timeout),
            4 => Some(Self::Kicked),
            5 => Some(Self::AuthFailed),
            _ => None,
        }
    }
}

fn encode_input_cmd(
    input: &PlayerInputCmd,
    redundant: &[PlayerInputCmd],
    last_server_tick: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(96);
    out.push(MSG_INPUT_CMD);
    out.extend_from_slice(&last_server_tick.to_le_bytes());
    write_player_input(&mut out, input);
    let cnt = redundant.len().min(3);
    out.push(cnt as u8);
    for r in &redundant[..cnt] {
        write_player_input(&mut out, r);
    }
    out
}

fn write_player_input(out: &mut Vec<u8>, inp: &PlayerInputCmd) {
    out.extend_from_slice(&inp.tick.to_le_bytes());
    out.extend_from_slice(&inp.move_x.to_le_bytes());
    out.extend_from_slice(&inp.move_z.to_le_bytes());
    out.extend_from_slice(&inp.yaw.to_le_bytes());
    out.extend_from_slice(&inp.pitch.to_le_bytes());
    out.push(u8::from(inp.jump) | (u8::from(inp.sprint) << 1));
    out.extend_from_slice(&inp.claimed_time_ms.to_le_bytes());
}

fn read_player_input(buf: &[u8], pos: &mut usize) -> Result<PlayerInputCmd, &'static str> {
    if *pos + 29 > buf.len() {
        return Err("EOF PlayerInputCmd");
    }
    let tick = u32::from_le_bytes(buf[*pos..*pos + 4].try_into().unwrap());
    let move_x = f32::from_le_bytes(buf[*pos + 4..*pos + 8].try_into().unwrap());
    let move_z = f32::from_le_bytes(buf[*pos + 8..*pos + 12].try_into().unwrap());
    let yaw = f32::from_le_bytes(buf[*pos + 12..*pos + 16].try_into().unwrap());
    let pitch = f32::from_le_bytes(buf[*pos + 16..*pos + 20].try_into().unwrap());
    let bits = buf[*pos + 20];
    let claimed_time_ms = u64::from_le_bytes(buf[*pos + 21..*pos + 29].try_into().unwrap());
    *pos += 29;
    Ok(PlayerInputCmd {
        tick,
        move_x,
        move_z,
        yaw,
        pitch,
        jump: (bits & 1) != 0,
        sprint: (bits & 2) != 0,
        claimed_time_ms,
    })
}

fn encode_actor_delta_packet(
    server_tick: u32,
    base_tick: u32,
    acked_input_tick: u32,
    world_time_ms: u64,
    full_actors: &[ReplicatedActor],
    deltas: &[ActorDelta],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(72 + full_actors.len() * 48 + deltas.len() * 24);
    out.push(MSG_ACTOR_DELTA_SNAPSHOT);
    out.extend_from_slice(&server_tick.to_le_bytes());
    out.extend_from_slice(&base_tick.to_le_bytes());
    out.extend_from_slice(&acked_input_tick.to_le_bytes());
    out.extend_from_slice(&world_time_ms.to_le_bytes());
    out.extend_from_slice(&(full_actors.len() as u16).to_le_bytes());
    for a in full_actors {
        write_actor(&mut out, a);
    }
    out.extend_from_slice(&(deltas.len() as u16).to_le_bytes());
    for d in deltas {
        d.write_to(&mut out);
    }
    out
}

fn decode_client_auth<'a>(payload: &'a [u8], cookie: &[u8; 32]) -> Option<(&'a str, &'a [u8])> {
    if payload.first() != Some(&MSG_CLIENT_AUTH)
        || payload.len() < 37
        || !ct_eq(&payload[1..33], cookie)
    {
        return None;
    }
    let name_len = usize::from(u16::from_le_bytes([payload[33], payload[34]]));
    let token_offset = 35 + name_len;
    if name_len > 48 || token_offset + 2 > payload.len() {
        return None;
    }
    let name = std::str::from_utf8(&payload[35..token_offset]).ok()?;
    let token_len = usize::from(u16::from_le_bytes([
        payload[token_offset],
        payload[token_offset + 1],
    ]));
    let token_start = token_offset + 2;
    let token = payload
        .get(token_start..token_start + token_len)
        .unwrap_or_default();
    Some((name, token))
}

fn encode_client_auth(cookie: &[u8; 32], player_name: &str, token: Option<&SessionToken>) -> Vec<u8> {
    let nb = player_name.as_bytes();
    let nl = nb.len().min(48);
    let tb = token.map(SessionToken::encode).unwrap_or_default();
    let mut out = Vec::with_capacity(1 + 32 + 2 + nl + 2 + tb.len());
    out.push(MSG_CLIENT_AUTH);
    out.extend_from_slice(cookie);
    out.extend_from_slice(&(nl as u16).to_le_bytes());
    out.extend_from_slice(&nb[..nl]);
    out.extend_from_slice(&(tb.len() as u16).to_le_bytes());
    out.extend_from_slice(&tb);
    out
}

fn encode_server_welcome(
    client_id: u32,
    assigned_entity_id: u32,
    server_tick: u32,
    tick_rate_hz: f32,
    world_seed: u64,
    token: &SessionToken,
) -> Vec<u8> {
    let tb = token.encode();
    let mut out = Vec::with_capacity(1 + 4 + 4 + 4 + 4 + 8 + 2 + tb.len());
    out.push(MSG_SERVER_WELCOME);
    out.extend_from_slice(&client_id.to_le_bytes());
    out.extend_from_slice(&assigned_entity_id.to_le_bytes());
    out.extend_from_slice(&server_tick.to_le_bytes());
    out.extend_from_slice(&tick_rate_hz.to_le_bytes());
    out.extend_from_slice(&world_seed.to_le_bytes());
    out.extend_from_slice(&(tb.len() as u16).to_le_bytes());
    out.extend_from_slice(&tb);
    out
}

fn encode_snapshot_chunk(
    snapshot_id: u32,
    baseline_tick: u32,
    chunk_idx: u16,
    chunk_count: u16,
    raw_len: u32,
    data: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 4 + 4 + 2 + 2 + 4 + 2 + data.len());
    out.push(MSG_SNAPSHOT_CHUNK);
    out.extend_from_slice(&snapshot_id.to_le_bytes());
    out.extend_from_slice(&baseline_tick.to_le_bytes());
    out.extend_from_slice(&chunk_idx.to_le_bytes());
    out.extend_from_slice(&chunk_count.to_le_bytes());
    out.extend_from_slice(&raw_len.to_le_bytes());
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(data);
    out
}

fn encode_snapshot_complete(snapshot_id: u32, baseline_tick: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(9);
    out.push(MSG_SNAPSHOT_COMPLETE);
    out.extend_from_slice(&snapshot_id.to_le_bytes());
    out.extend_from_slice(&baseline_tick.to_le_bytes());
    out
}

fn encode_client_rpc_msg(rpc_id: u32, rpc: &ClientRpc) -> Vec<u8> {
    let body = rpc.encode();
    let mut out = Vec::with_capacity(5 + body.len());
    out.push(MSG_CLIENT_RPC);
    out.extend_from_slice(&rpc_id.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn encode_server_event_msg(event: &ServerEvent) -> Vec<u8> {
    let body = event.encode();
    let mut out = Vec::with_capacity(1 + body.len());
    out.push(MSG_SERVER_EVENT);
    out.extend_from_slice(&body);
    out
}

// ============================================================================
// 4. Unified ETAS v12 Server (Dedicated Server & Listen Server)
// ============================================================================

#[derive(Clone)]
pub struct EtasServerConfig {
    pub session_key: [u8; 32],
    /// Optional server static X25519 private key (auto-generated via OS CSPRNG if `None`).
    pub server_identity_priv: Option<[u8; 32]>,
    pub auth_mode: EtasAuthMode,
    pub tick_rate_hz: f32,
    pub snapshot_rate_hz: f32,
    pub interest_radius_m: f32,
    pub max_clients: usize,
    pub max_actors_per_snapshot: usize,
    pub max_world_objects_per_client: usize,
    pub max_world_objects_total: usize,
    pub weather_broadcast_hz: f32,
    pub is_listen_server: bool,
    pub host_player_name: Option<String>,
    pub world_seed: u64,
    /// Server authority policy: `false` by default in shipped player and dedicated servers.
    /// Only when `true` may unprivileged remote clients execute world-level RPCs (weather/flags/quests/AddItem).
    pub allow_client_world_rpcs: bool,
}

impl fmt::Debug for EtasServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EtasServerConfig")
            .field("session_key", &"[REDACTED]")
            .field(
                "server_identity_priv",
                &self.server_identity_priv.as_ref().map(|_| "[REDACTED]"),
            )
            .field("auth_mode", &self.auth_mode)
            .field("tick_rate_hz", &self.tick_rate_hz)
            .field("snapshot_rate_hz", &self.snapshot_rate_hz)
            .field("interest_radius_m", &self.interest_radius_m)
            .field("max_clients", &self.max_clients)
            .field("max_actors_per_snapshot", &self.max_actors_per_snapshot)
            .field(
                "max_world_objects_per_client",
                &self.max_world_objects_per_client,
            )
            .field("max_world_objects_total", &self.max_world_objects_total)
            .field("weather_broadcast_hz", &self.weather_broadcast_hz)
            .field("is_listen_server", &self.is_listen_server)
            .field("host_player_name", &self.host_player_name)
            .field("world_seed", &self.world_seed)
            .field("allow_client_world_rpcs", &self.allow_client_world_rpcs)
            .finish()
    }
}

impl EtasServerConfig {
    pub fn dedicated(session_key: [u8; 32]) -> Self {
        Self {
            session_key,
            server_identity_priv: None,
            auth_mode: EtasAuthMode::FriendsCoopSharedKey,
            tick_rate_hz: 60.0,
            snapshot_rate_hz: 30.0,
            interest_radius_m: 500.0,
            max_clients: 32,
            max_actors_per_snapshot: 64,
            max_world_objects_per_client: DEFAULT_MAX_WORLD_OBJECTS_PER_CLIENT,
            max_world_objects_total: DEFAULT_MAX_WORLD_OBJECTS_TOTAL,
            weather_broadcast_hz: 1.0,
            is_listen_server: false,
            host_player_name: None,
            world_seed: 0xE7A5_0012,
            allow_client_world_rpcs: false,
        }
    }

    pub fn listen(session_key: [u8; 32], host_player_name: impl Into<String>) -> Self {
        Self {
            is_listen_server: true,
            host_player_name: Some(host_player_name.into()),
            ..Self::dedicated(session_key)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EtasServerPerfStats {
    pub ticks_executed: u64,
    pub tick_cost_us_mean: f64,
    pub tick_cost_us_p95: f64,
    pub tick_cost_us_max: f64,
    pub rejected_packets: u64,
    pub handshake_rejections: u64,
    pub cheat_rejections: u64,
}

struct PendingHandshake {
    source: HandshakeSource,
    cookie: [u8; 32],
    cipher: SessionCipher,
    created_at: Instant,
}

impl PendingHandshake {
    fn authenticate(
        mut entry: OccupiedEntry<'_, u64, Self>,
        open: impl FnOnce(&mut SessionCipher) -> Result<Vec<u8>, CryptoError>,
    ) -> Result<(Self, Vec<u8>), CryptoError> {
        let plaintext = open(&mut entry.get_mut().cipher)?;
        Ok((entry.remove(), plaintext))
    }
}

struct ConnectedClient {
    client_id: u32,
    entity_id: u32,
    player_name: String,
    privileged: bool,
    link: EncryptedPeerLink,
    last_input_tick: u32,
    pending_inputs: VecDeque<PlayerInputCmd>,
    input_budget: u8,
    pending_vehicle_drive: Option<(u32, f32, f32)>,
    rpc_budget: u16,
    rejected_rpc_strikes: u16,
    overflowed: bool,
    last_fire_ms: u64,
    confirmed_server_tick: u32,
    sent_baselines: VecDeque<(u32, HashMap<u32, ReplicatedActor>)>,
    known_actors: HashSet<u32>,
    scheduler: RelevancyScheduler,
    awaiting_snapshot_id: Option<u32>,
    buffered_events: Vec<ServerEvent>,
}

/// Authoritative ETAS v12 server powering both Dedicated Server and Listen Server modes
/// over any pluggable [`EtasTransport`].
pub struct EtasServer<T: EtasTransport> {
    transport: T,
    config: EtasServerConfig,
    /// Shared room key (friends co-op mode). Never used to sign session tokens.
    session_secret: SessionSecret,
    /// Server-only CSPRNG secret used exclusively for stateless handshake cookies.
    cookie_secret: SessionSecret,
    /// Server-only CSPRNG secret used exclusively for signing and verifying [`SessionToken`]s.
    token_secret: SessionSecret,
    /// Server static X25519 identity key pair bound into handshake DH + HKDF.
    server_identity: ServerIdentityKey,
    /// Maps `client_id -> latest authenticated session_id` for constant-time token binding.
    issued_tokens: HashMap<u32, u64>,
    /// Tracks placed world object IDs per source IP (for IP-backed transports) so reconnecting
    /// without a resume token cannot reset the per-client placement cap.
    object_owner_ip: HashMap<u64, std::net::IpAddr>,
    /// Bounded replay filter for verified `client_nonce` values.
    seen_hello_nonces: VecDeque<[u8; 32]>,
    seen_hello_set: HashSet<[u8; 32]>,
    /// Core ETAS causal judging engine, integer-mm `EtasTimeline`, and SHA-256 `EtasDecisionLog`.
    pub etas_engine: EtasServerEngine,
    /// Full replicated game state (actors, inventories, static objects, flags, weather, vehicles, AI).
    pub world: ReplicatedWorldState,
    pub lag_comp: LagCompHistory,
    pub server_tick: u32,
    tick_dt: f32,
    tick_accum_s: f32,
    snapshot_stride: u32,
    weather_stride: u32,
    next_client_id: u32,
    next_entity_id: u32,
    next_snapshot_id: u32,
    host_client_id: Option<u32>,
    host_entity_id: Option<u32>,
    host_pending_inputs: VecDeque<PlayerInputCmd>,
    pending_handshakes: HashMap<u64, PendingHandshake>,
    clients: HashMap<PeerId, ConnectedClient>,
    session_to_peer: HashMap<u64, PeerId>,
    ticks_total: u64,
    tick_durations_us: VecDeque<f64>,
    rejected_packets: u64,
    handshake_rejections: u64,
    cheat_rejections: u64,
    pending_world_obj_ops: Vec<WorldObjectOp>,
}

impl<T: EtasTransport> EtasServer<T> {
    pub fn new(transport: T, config: EtasServerConfig) -> Self {
        let tick_hz = config.tick_rate_hz.clamp(10.0, 120.0);
        let tick_dt = 1.0 / tick_hz;
        let snap_hz = config.snapshot_rate_hz.clamp(1.0, tick_hz);
        let snapshot_stride = (tick_hz / snap_hz).round().max(1.0) as u32;
        let weather_hz = config.weather_broadcast_hz.clamp(0.1, tick_hz);
        let weather_stride = (tick_hz / weather_hz).round().max(1.0) as u32;

        let mut etas_engine = EtasServerEngine::new(EtasTimingConfig::STARTING);
        // Live sessions track HP pools and mark out-of-play ONLY when HP reaches 0 (clearing on respawn).
        etas_engine.auto_out_of_play_on_hit = false;
        etas_engine.hit_radius_mm = ETAS_SERVER_HIT_RADIUS_MM;
        let mut world = ReplicatedWorldState::new(config.world_seed);
        let mut next_client_id = 1u32;
        let mut next_entity_id = 1u32;
        let mut host_client_id = None;
        let mut host_entity_id = None;

        if config.is_listen_server {
            let cid = next_client_id;
            next_client_id += 1;
            let eid = next_entity_id;
            next_entity_id += 1;
            world
                .actors
                .insert(eid, ReplicatedActor::new_player(eid, cid, Vec3::ZERO));
            etas_engine.spawn_entity(
                eid,
                EventTime::new(0),
                PosMm::new(0, ACTOR_TORSO_HEIGHT_MM, 0),
                VelMmS::default(),
            );
            host_client_id = Some(cid);
            host_entity_id = Some(eid);
        }

        let session_secret = SessionSecret::from_bytes(config.session_key);
        let cookie_secret = SessionSecret::generate();
        let token_secret = SessionSecret::generate();
        let server_identity = match config.server_identity_priv {
            Some(priv_bytes) => ServerIdentityKey::from_private_bytes(priv_bytes),
            None => ServerIdentityKey::generate(),
        };

        Self {
            transport,
            config,
            session_secret,
            cookie_secret,
            token_secret,
            server_identity,
            issued_tokens: HashMap::new(),
            object_owner_ip: HashMap::new(),
            seen_hello_nonces: VecDeque::with_capacity(MAX_SEEN_HELLOS),
            seen_hello_set: HashSet::with_capacity(MAX_SEEN_HELLOS),
            etas_engine,
            world,
            lag_comp: LagCompHistory::new(32),
            server_tick: 0,
            tick_dt,
            tick_accum_s: 0.0,
            snapshot_stride,
            weather_stride,
            next_client_id,
            next_entity_id,
            next_snapshot_id: 1,
            host_client_id,
            host_entity_id,
            host_pending_inputs: VecDeque::new(),
            pending_handshakes: HashMap::new(),
            clients: HashMap::new(),
            session_to_peer: HashMap::new(),
            ticks_total: 0,
            tick_durations_us: VecDeque::with_capacity(MAX_TICK_SAMPLES),
            rejected_packets: 0,
            handshake_rejections: 0,
            cheat_rejections: 0,
            pending_world_obj_ops: Vec::new(),
        }
    }

    /// Server's 32-byte static X25519 identity public key (for client pinning / matchmaking tickets).
    pub fn static_public_key(&self) -> [u8; 32] {
        self.server_identity.public_key()
    }

    /// Number of currently allocated half-open handshakes (strictly bounded by `MAX_PENDING_HANDSHAKES`).
    pub fn pending_handshake_count(&self) -> usize {
        self.pending_handshakes.len()
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn local_peer_id(&self) -> PeerId {
        self.transport.local_peer_id()
    }

    pub fn host_client_id(&self) -> Option<u32> {
        self.host_client_id
    }

    pub fn host_entity_id(&self) -> Option<u32> {
        self.host_entity_id
    }

    pub fn connected_client_count(&self) -> usize {
        self.clients.len() + usize::from(self.host_client_id.is_some())
    }

    pub fn remote_client_count(&self) -> usize {
        self.clients.len()
    }

    pub fn bandwidth_stats(&self) -> BandwidthStats {
        self.transport.bandwidth_snapshot()
    }

    pub fn replay_digest_hex(&self) -> String {
        self.etas_engine.decision_log.replay_digest_hex()
    }

    pub fn perf_stats(&self) -> EtasServerPerfStats {
        let ticks_executed = self.ticks_total;
        if self.tick_durations_us.is_empty() {
            return EtasServerPerfStats {
                ticks_executed,
                rejected_packets: self.rejected_packets,
                handshake_rejections: self.handshake_rejections,
                cheat_rejections: self.cheat_rejections,
                ..Default::default()
            };
        }
        let mut sorted: Vec<f64> = self.tick_durations_us.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let sum: f64 = sorted.iter().sum();
        let p95_idx = ((sorted.len() as f64) * 0.95).floor() as usize;
        EtasServerPerfStats {
            ticks_executed,
            tick_cost_us_mean: sum / sorted.len() as f64,
            tick_cost_us_p95: sorted[p95_idx.min(sorted.len() - 1)],
            tick_cost_us_max: *sorted.last().unwrap_or(&0.0),
            rejected_packets: self.rejected_packets,
            handshake_rejections: self.handshake_rejections,
            cheat_rejections: self.cheat_rejections,
        }
    }

    pub fn submit_local_host_input(&mut self, input: PlayerInputCmd) {
        if let Some(clean) = input.sanitized() {
            self.host_pending_inputs.push_back(clean);
        }
    }

    pub fn submit_authoritative_rpc(&mut self, rpc: ClientRpc) -> Result<(), String> {
        let cid = self.host_client_id.unwrap_or(0);
        let eid = self.host_entity_id.unwrap_or(0);
        self.execute_rpc(None, cid, eid, true, rpc)
    }

    /// Authoritatively respawn an actor: restores full HP, moves to `pos_m`, clears ETAS
    /// `out_of_play` so subsequent moves and shots are judged normally, and broadcasts state.
    pub fn respawn_actor(&mut self, entity_id: u32, pos_m: Vec3) -> Result<(), String> {
        if !pos_m.is_finite() {
            return Err("non-finite respawn position".to_string());
        }
        let actor = self
            .world
            .actors
            .get_mut(&entity_id)
            .ok_or_else(|| "actor not found".to_string())?;
        actor.hp_tenths = 1000;
        actor.pos_mm = meters_to_mm(pos_m);
        actor.vel_mms = [0; 3];
        actor.revision = actor.revision.wrapping_add(1);
        let pos_mm = actor.pos_mm;
        let now_ns = (self.current_sim_time_ms() as i64).saturating_mul(1_000_000);
        self.etas_engine.clear_out_of_play(entity_id);
        self.etas_engine.spawn_entity(
            entity_id,
            EventTime::new(now_ns),
            PosMm::new(
                i64::from(pos_mm[0]),
                i64::from(pos_mm[1]).saturating_add(ACTOR_TORSO_HEIGHT_MM),
                i64::from(pos_mm[2]),
            ),
            VelMmS::default(),
        );
        self.send_actor_snapshots(true);
        Ok(())
    }

    pub fn advance(&mut self, dt_s: f32) -> u32 {
        self.tick_accum_s += dt_s.clamp(0.0, 0.25);
        let mut ran = 0u32;
        while self.tick_accum_s >= self.tick_dt && ran < 4 {
            self.tick_accum_s -= self.tick_dt;
            self.tick_once();
            ran += 1;
        }
        if ran == 0 {
            self.pump_network_only();
        }
        ran
    }

    fn current_sim_time_ms(&self) -> u64 {
        let dt_ms = (self.tick_dt * 1000.0).round() as u64;
        u64::from(self.server_tick) * dt_ms
    }

    fn flush_pending_world_ops(&mut self) {
        if !self.pending_world_obj_ops.is_empty() {
            let ops = std::mem::take(&mut self.pending_world_obj_ops);
            for chunk in ops.chunks(20) {
                self.broadcast_reliable_event(ServerEvent::WorldObjectBatch {
                    server_tick: self.server_tick,
                    ops: chunk.to_vec(),
                });
            }
        }
    }

    fn drain_client_inputs(&mut self) {
        let now_ns = (self.current_sim_time_ms() as i64).saturating_mul(1_000_000);
        // Step 1: Collect budgeted inputs (1 input/tick sustained, max 2/tick catch-up burst),
        // chaining each input from the previous candidate actor so catch-up moves accumulate
        // rather than overwriting each other, and submit each to the ETAS causal judge.
        let mut submitted: Vec<(u32, u32, PlayerInputCmd, ReplicatedActor)> = Vec::new();
        for client in self.clients.values_mut() {
            let max_this_tick = client.input_budget.min(MAX_INPUTS_PER_SINGLE_TICK);
            let mut applied_count = 0u8;
            let mut working_actor = self.world.actors.get(&client.entity_id).copied();
            while applied_count < max_this_tick {
                let Some(inp) = client.pending_inputs.pop_front() else {
                    break;
                };
                if inp.tick <= client.last_input_tick {
                    continue;
                }
                client.last_input_tick = inp.tick;
                client.input_budget = client.input_budget.saturating_sub(1);
                applied_count += 1;

                if let Some(ref mut actor_state) = working_actor {
                    step_player_kinematics(actor_state, &inp, self.tick_dt, 6.0);
                    let candidate = *actor_state;
                    let claimed_ns = if inp.claimed_time_ms > 0 {
                        (inp.claimed_time_ms as i64)
                            .saturating_mul(1_000_000)
                            .min(now_ns)
                    } else {
                        now_ns
                    };
                    let pkt = EtasInputPacket {
                        client_id: client.client_id,
                        entity_id: client.entity_id,
                        seq: inp.tick,
                        claimed_time: ClaimedTime::new(claimed_ns),
                        action: EtasClientAction::Move {
                            vel: VelMmS::new(
                                i64::from(candidate.vel_mms[0]),
                                i64::from(candidate.vel_mms[1]),
                                i64::from(candidate.vel_mms[2]),
                            ),
                        },
                    };
                    self.etas_engine.ingest_packet(WireTime::new(now_ns), pkt);
                    submitted.push((client.client_id, client.entity_id, inp, candidate));
                }
            }
        }

        // Step 2: Resolve through the ETAS judging frontier and APPLY committed verdicts in order.
        let decisions = self.etas_engine.resolve_up_to(EventTime::new(now_ns));
        for rec in &decisions {
            if !rec.applied {
                self.cheat_rejections = self.cheat_rejections.saturating_add(1);
                continue;
            }
            if let Some((_, _, _inp, candidate)) = submitted
                .iter()
                .find(|(cid, eid, inp, _)| {
                    *cid == rec.key.client_id && *eid == rec.entity_id && inp.tick == rec.key.seq
                })
            {
                if let Some(actor) = self.world.actors.get_mut(&rec.entity_id) {
                    if actor.vehicle_id == 0 {
                        *actor = *candidate;
                        actor.revision = actor.revision.wrapping_add(1);
                        self.etas_engine.spawn_entity(
                            rec.entity_id,
                            EventTime::new(now_ns),
                            PosMm::new(
                                i64::from(actor.pos_mm[0]),
                                i64::from(actor.pos_mm[1]).saturating_add(ACTOR_TORSO_HEIGHT_MM),
                                i64::from(actor.pos_mm[2]),
                            ),
                            VelMmS::new(
                                i64::from(actor.vel_mms[0]),
                                i64::from(actor.vel_mms[1]),
                                i64::from(actor.vel_mms[2]),
                            ),
                        );
                    }
                }
            }
        }
    }

    pub fn tick_once(&mut self) {
        let t0 = Instant::now();
        self.poll_network();
        self.server_tick = self.server_tick.wrapping_add(1);
        self.ticks_total = self.ticks_total.saturating_add(1);

        let dt_ms = (self.tick_dt * 1000.0).round() as u64;
        self.world.weather.world_time_ms = self.world.weather.world_time_ms.saturating_add(dt_ms);

        // Refill each remote client's input & RPC token buckets.
        for client in self.clients.values_mut() {
            client.input_budget = client.input_budget.saturating_add(1).min(MAX_INPUT_BURST);
            client.rpc_budget = client
                .rpc_budget
                .saturating_add(RPC_REFILL_PER_TICK)
                .min(MAX_RPC_BURST);
        }

        // Step local listen-server host inputs through ETAS judge.
        if let Some(host_eid) = self.host_entity_id {
            let now_ns = (self.current_sim_time_ms() as i64).saturating_mul(1_000_000);
            let host_cid = self.host_client_id.unwrap_or(1);
            let mut host_submitted: Vec<(u32, ReplicatedActor)> = Vec::new();
            while let Some(inp) = self.host_pending_inputs.pop_front() {
                if let Some(&actor) = self.world.actors.get(&host_eid) {
                    let mut candidate = actor;
                    step_player_kinematics(&mut candidate, &inp, self.tick_dt, 6.0);
                    let pkt = EtasInputPacket {
                        client_id: host_cid,
                        entity_id: host_eid,
                        seq: inp.tick,
                        claimed_time: ClaimedTime::new(now_ns),
                        action: EtasClientAction::Move {
                            vel: VelMmS::new(
                                i64::from(candidate.vel_mms[0]),
                                i64::from(candidate.vel_mms[1]),
                                i64::from(candidate.vel_mms[2]),
                            ),
                        },
                    };
                    self.etas_engine.ingest_packet(WireTime::new(now_ns), pkt);
                    host_submitted.push((inp.tick, candidate));
                }
            }
            if !host_submitted.is_empty() {
                let host_verdicts = self.etas_engine.resolve_up_to(EventTime::new(now_ns));
                for rec in &host_verdicts {
                    if rec.applied && rec.entity_id == host_eid {
                        if let Some((_, candidate)) =
                            host_submitted.iter().find(|(seq, _)| *seq == rec.key.seq)
                        {
                            if let Some(actor) = self.world.actors.get_mut(&host_eid) {
                                *actor = *candidate;
                                actor.revision = actor.revision.wrapping_add(1);
                            }
                        }
                    }
                }
            }
        }

        // Step remote clients' queued inputs through input budget + ETAS judge.
        self.drain_client_inputs();

        // Apply one queued drive input per client per tick, independent of on-foot input.
        let mut updated_vehicles = Vec::new();
        for client in self.clients.values_mut() {
            if let Some((vehicle_id, throttle, steer)) = client.pending_vehicle_drive.take() {
                if let Some(v) = self.world.vehicles.get_mut(&vehicle_id) {
                    if v.driver_entity_id() == Some(client.entity_id) || client.privileged {
                        step_vehicle_kinematics(v, throttle, steer, self.tick_dt);
                        updated_vehicles.push(v.clone());
                    }
                }
            }
        }

        // Sync passengers inside vehicles & broadcast stepped vehicle states.
        self.world.sync_vehicle_passengers();
        for v in updated_vehicles {
            self.broadcast_reliable_event(ServerEvent::VehicleState {
                server_tick: self.server_tick,
                vehicle: v,
            });
        }
        let now_ns = (self.current_sim_time_ms() as i64).saturating_mul(1_000_000);
        if !self.world.ai_entities.is_empty() {
            self.world.step_ai(self.tick_dt);
            for ai in self.world.ai_entities.values() {
                assert!(
                    !self.world.actors.contains_key(&ai.ai_id),
                    "AI and actor share entity ID {}",
                    ai.ai_id
                );
                self.etas_engine.spawn_entity(
                    ai.ai_id,
                    EventTime::new(now_ns),
                    PosMm::new(
                        i64::from(ai.pos_mm[0]),
                        i64::from(ai.pos_mm[1]).saturating_add(ACTOR_TORSO_HEIGHT_MM),
                        i64::from(ai.pos_mm[2]),
                    ),
                    VelMmS::default(),
                );
            }
        }
        // Prune EtasTimeline segments older than 2x the 200 ms rewind cap so memory stays O(entities).
        self.etas_engine
            .timeline
            .prune_older_than(EventTime::new(now_ns.saturating_sub(ETAS_REWIND_CAP_NS.saturating_mul(2))));

        // Record authoritative hitbox history for 200 ms lag compensation.
        let now_sim_ms = self.current_sim_time_ms();
        self.lag_comp.record(self.server_tick, now_sim_ms, &self.world);

        // Flush batched world object ops reliably.
        self.flush_pending_world_ops();

        // Broadcast weather/clock at configured rate (default 1 Hz).
        if self.server_tick.is_multiple_of(self.weather_stride) {
            self.broadcast_reliable_event(ServerEvent::WeatherClockUpdate {
                server_tick: self.server_tick,
                state: self.world.weather,
            });
        }

        // Broadcast AI states at snapshot cadence.
        if !self.world.ai_entities.is_empty()
            && self.server_tick.is_multiple_of(self.snapshot_stride)
        {
            let all_ai: Vec<_> = self.world.ai_entities.values().copied().collect();
            for chunk in all_ai.chunks(16) {
                self.broadcast_reliable_event(ServerEvent::AiBatch {
                    server_tick: self.server_tick,
                    entities: chunk.to_vec(),
                });
            }
        }

        // Send actor delta snapshots at snapshot cadence.
        if self.server_tick.is_multiple_of(self.snapshot_stride) {
            self.send_actor_snapshots(false);
        }

        self.check_peer_timeouts();
        self.pump_all_clients();

        let elapsed_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        if self.tick_durations_us.len() >= MAX_TICK_SAMPLES {
            self.tick_durations_us.pop_front();
        }
        self.tick_durations_us.push_back(elapsed_us);
    }

    pub fn all_clients_idle(&self) -> bool {
        self.pending_world_obj_ops.is_empty()
            && self.clients.values().all(|c| {
                c.awaiting_snapshot_id.is_none()
                    && !c.link.has_pending_reliable()
                    && c.pending_inputs.is_empty()
            })
    }

    pub fn flush_weather_now(&mut self) {
        self.flush_pending_world_ops();
        self.broadcast_reliable_event(ServerEvent::WeatherClockUpdate {
            server_tick: self.server_tick,
            state: self.world.weather,
        });
        if !self.world.ai_entities.is_empty() {
            let all_ai: Vec<_> = self.world.ai_entities.values().copied().collect();
            for chunk in all_ai.chunks(16) {
                self.broadcast_reliable_event(ServerEvent::AiBatch {
                    server_tick: self.server_tick,
                    entities: chunk.to_vec(),
                });
            }
        }
        self.send_actor_snapshots(true);
        self.pump_all_clients();
    }

    /// Re-send a full unreliable actor snapshot to all connected clients without queuing new
    /// reliable traffic (used while settling under packet loss).
    pub fn resend_actor_snapshots(&mut self) {
        self.send_actor_snapshots(true);
        self.pump_all_clients();
    }

    /// Poll incoming packets, drain late-arriving inputs/object ops, and pump outgoing reliable/ACK
    /// queues without advancing `server_tick` or `world_time_ms`.
    pub fn pump_network_only(&mut self) {
        self.poll_network();
        let had_inputs = self.clients.values().any(|c| !c.pending_inputs.is_empty());
        if had_inputs {
            self.drain_client_inputs();
            self.world.sync_vehicle_passengers();
        }
        self.flush_pending_world_ops();
        if had_inputs {
            self.send_actor_snapshots(true);
        }
        self.pump_all_clients();
    }

    fn poll_network(&mut self) {
        let mtu = self.transport.mtu().min(ETAS_MAX_MTU);
        let events = self.transport.poll_events();
        for ev in events {
            match ev {
                EtasTransportEvent::Datagram { from, payload } => {
                    if payload.len() > mtu || payload.len() < 9 {
                        self.rejected_packets += 1;
                        continue;
                    }
                    self.handle_datagram(from, &payload);
                }
                EtasTransportEvent::PeerConnected(_) => {}
                EtasTransportEvent::PeerDisconnected { peer, .. } => {
                    self.disconnect_client_peer(peer, None);
                }
            }
        }
    }

    fn handle_datagram(&mut self, src: PeerId, bytes: &[u8]) {
        if bytes[0..4] != ETAS_WIRE_MAGIC {
            self.rejected_packets += 1;
            return;
        }
        let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if ver != ETAS_PROTOCOL_VERSION {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        }
        match bytes[8] {
            PKT_KIND_CLIENT_HELLO => self.handle_client_hello(src, bytes),
            PKT_KIND_ENCRYPTED => self.handle_encrypted_datagram(src, bytes),
            _ => {
                self.rejected_packets += 1;
            }
        }
    }

    fn handshake_source(&self, peer: PeerId) -> HandshakeSource {
        self.transport
            .peer_addr(peer)
            .map_or(HandshakeSource::Peer(peer), HandshakeSource::Socket)
    }

    fn handle_client_hello(&mut self, src: PeerId, bytes: &[u8]) {
        let Ok(hello) = EtasHelloPacket::decode_and_verify(bytes, self.session_secret.as_bytes())
        else {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        };
        if hello.protocol_version != ETAS_PROTOCOL_VERSION {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        }
        if self.clients.len() >= self.config.max_clients && !self.clients.contains_key(&src) {
            self.handshake_rejections += 1;
            return;
        }

        let source = self.handshake_source(src);

        // Step 1 (Stateless Cookie Retry): Before performing ANY X25519 work or allocating
        // pending state, require a valid retry cookie bound to the source and client nonce.
        // The 73-byte reply is smaller than the 180-byte hello.
        if hello.cookie == [0u8; 32] {
            let bucket = unix_now_s() / 30;
            let retry_cookie = compute_retry_cookie(
                self.cookie_secret.as_bytes(),
                source,
                &hello.client_nonce,
                bucket,
            );
            let retry = EtasCookieRetryPacket {
                client_nonce: hello.client_nonce,
                cookie: retry_cookie,
            };
            let wire = retry.encode();
            let _ = self
                .transport
                .send_datagram(src, TransportChannelHint::Control, &wire);
            return;
        }

        if !verify_retry_cookie(
            self.cookie_secret.as_bytes(),
            source,
            &hello.client_nonce,
            &hello.cookie,
        ) {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        }

        // Reject replayed ClientHello nonces (bounded ring buffer).
        if self.seen_hello_set.contains(&hello.client_nonce) {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        }

        // Evict stale half-open handshakes (> 5 s) and enforce global and per-IP caps.
        self.pending_handshakes
            .retain(|_, p| p.created_at.elapsed() < Duration::from_secs(5));
        let source_pending = self
            .pending_handshakes
            .values()
            .filter(|p| p.source.same_host(source))
            .count();
        if self.pending_handshakes.len() >= MAX_PENDING_HANDSHAKES
            || source_pending >= MAX_PENDING_HANDSHAKES_PER_SOURCE
        {
            self.handshake_rejections += 1;
            return;
        }

        // Perform ephemeral-ephemeral (dh_ee) + ephemeral-static server-identity (dh_es) X25519 DH.
        let server_eph_priv = random_bytes_32();
        let server_eph_pub = x25519_public_key(&server_eph_priv);
        let Ok(dh_ee) = x25519_diffie_hellman(&server_eph_priv, &hello.client_eph_pub) else {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        };
        let Ok(dh_es) = self.server_identity.dh(&hello.client_eph_pub) else {
            self.rejected_packets += 1;
            self.handshake_rejections += 1;
            return;
        };

        // Record verified hello nonce in bounded replay filter.
        if self.seen_hello_nonces.len() >= MAX_SEEN_HELLOS {
            if let Some(old_nonce) = self.seen_hello_nonces.pop_front() {
                self.seen_hello_set.remove(&old_nonce);
            }
        }
        self.seen_hello_nonces.push_back(hello.client_nonce);
        self.seen_hello_set.insert(hello.client_nonce);

        let server_nonce = random_bytes_32();
        let session_id = random_u64().max(1);
        let server_static_pub = self.server_identity.public_key();
        let cookie = compute_cookie(
            self.cookie_secret.as_bytes(),
            src,
            &hello.client_nonce,
            &server_nonce,
            session_id,
        );
        let challenge = EtasChallengePacket {
            server_nonce,
            server_eph_pub,
            server_static_pub,
            cookie,
            session_id,
        };
        let wire = challenge.encode(self.session_secret.as_bytes(), &hello.client_nonce);
        // Bind full handshake transcript (verified ClientHello + ServerChallenge) into HKDF.
        let transcript_hash = sha256_transcript(&[bytes, &wire]);
        let cipher = SessionCipher::derive(
            false,
            self.session_secret.as_bytes(),
            &dh_ee,
            &dh_es,
            &server_static_pub,
            &hello.client_nonce,
            &server_nonce,
            session_id,
            &transcript_hash,
        );

        self.pending_handshakes.insert(
            session_id,
            PendingHandshake {
                source,
                cookie,
                cipher,
                created_at: Instant::now(),
            },
        );
        let _ = self
            .transport
            .send_datagram(src, TransportChannelHint::Control, &wire);
    }

    fn handle_encrypted_datagram(&mut self, src: PeerId, bytes: &[u8]) {
        let Ok((session_id, packet_nonce, ct)) = unwrap_encrypted_packet(bytes) else {
            self.rejected_packets += 1;
            return;
        };

        let source = self.handshake_source(src);
        if let Entry::Occupied(entry) = self.pending_handshakes.entry(session_id) {
            if entry.get().source != source {
                self.rejected_packets += 1;
                return;
            }
            let Ok((pending, plaintext)) = PendingHandshake::authenticate(entry, |cipher| {
                cipher.open_packet(ETAS_PROTOCOL_VERSION, packet_nonce, ct)
            }) else {
                self.rejected_packets += 1;
                self.handshake_rejections += 1;
                return;
            };
            let frame = InnerFrame::decode(&plaintext).ok();
            let Some((player_name, token_bytes, reliable_seq)) = frame.as_ref().and_then(|frame| {
                decode_client_auth(&frame.payload, &pending.cookie)
                    .map(|(name, token)| (name, token, frame.reliable_seq))
            }) else {
                self.rejected_packets += 1;
                self.handshake_rejections += 1;
                let mut link = EncryptedPeerLink::new(pending.cipher);
                let _ = link.send_unreliable(
                    &mut self.transport,
                    src,
                    vec![MSG_DISCONNECT, EtasDisconnectReason::AuthFailed as u8],
                );
                return;
            };
            let mut resumed_client_id = None;
            let mut resumed_privileged = false;
            if !token_bytes.is_empty() {
                if let Ok((tok, _)) = SessionToken::decode(token_bytes) {
                    // Verify token strictly with server-only `token_secret` (NEVER `session_secret`)
                    // AND check constant-time binding to the latest authenticated `session_id`.
                    if let Some(&expected_sid) = self.issued_tokens.get(&tok.client_id) {
                        if tok
                            .verify(
                                self.token_secret.as_bytes(),
                                Some(expected_sid),
                                unix_now_s(),
                            )
                            .is_ok()
                        {
                            resumed_client_id = Some(tok.client_id);
                            resumed_privileged =
                                tok.is_privileged() && self.config.allow_client_world_rpcs;
                        } else {
                            self.cheat_rejections = self.cheat_rejections.saturating_add(1);
                        }
                    } else {
                        self.cheat_rejections = self.cheat_rejections.saturating_add(1);
                    }
                } else {
                    self.cheat_rejections = self.cheat_rejections.saturating_add(1);
                }
            }

            let stale_peers: Vec<PeerId> = self
                .clients
                .iter()
                .filter_map(|(&p, c)| {
                    if p == src || resumed_client_id == Some(c.client_id) {
                        Some(p)
                    } else {
                        None
                    }
                })
                .collect();
            for stale in stale_peers {
                if stale == src {
                    // A renegotiation on the same endpoint still needs its transport route.
                    self.remove_client_session(stale, None);
                } else {
                    self.disconnect_client_peer(stale, Some(EtasDisconnectReason::Kicked));
                }
            }

            let client_id = if let Some(cid) = resumed_client_id {
                cid
            } else {
                let id = self.next_client_id;
                let Some(next_cid) = self.next_client_id.checked_add(1) else {
                    self.handshake_rejections += 1;
                    return;
                };
                self.next_client_id = next_cid;
                id
            };
            let entity_id = loop {
                let id = self.next_entity_id;
                let Some(next) = id.checked_add(1) else {
                    self.handshake_rejections += 1;
                    return;
                };
                self.next_entity_id = next;
                if !self.world.ai_entities.contains_key(&id) && !self.world.actors.contains_key(&id)
                {
                    break id;
                }
            };
            // Promote authenticated peer into transport's protected verified peer table.
            self.transport.mark_peer_verified(src);

            let privileged = resumed_privileged || self.config.allow_client_world_rpcs;
            let role_flags = if privileged { TOKEN_ROLE_PRIVILEGED } else { 0 };
            let token = SessionToken::mint(
                self.token_secret.as_bytes(),
                client_id,
                session_id,
                player_name,
                unix_now_s(),
                TOKEN_TTL_S,
                role_flags,
            );
            // Bind `client_id` to this authenticated `session_id` (rotates out any prior token).
            self.issued_tokens.insert(client_id, session_id);

            let spawn_x = (client_id as f32) * 2.0;
            let actor =
                ReplicatedActor::new_player(entity_id, client_id, Vec3::new(spawn_x, 0.0, 0.0));
            self.world.actors.insert(entity_id, actor);
            let now_ns = (self.current_sim_time_ms() as i64).saturating_mul(1_000_000);
            self.etas_engine.clear_out_of_play(entity_id);
            self.etas_engine.spawn_entity(
                entity_id,
                EventTime::new(now_ns),
                PosMm::new(
                    i64::from(actor.pos_mm[0]),
                    i64::from(actor.pos_mm[1]).saturating_add(ACTOR_TORSO_HEIGHT_MM),
                    i64::from(actor.pos_mm[2]),
                ),
                VelMmS::default(),
            );

            for c in self.clients.values_mut() {
                c.known_actors.insert(entity_id);
            }
            self.broadcast_reliable_event(ServerEvent::ActorSpawn {
                server_tick: self.server_tick,
                actor,
            });

            let snapshot_id = self.next_snapshot_id;
            self.next_snapshot_id += 1;
            let (raw_len, compressed) = self.world.encode_compressed_snapshot(client_id);
            let chunk_bytes = self
                .transport
                .mtu()
                .saturating_sub(280)
                .clamp(256, ETAS_SNAPSHOT_CHUNK_BYTES);
            let chunks: Vec<&[u8]> = if compressed.is_empty() {
                vec![&[][..]]
            } else {
                compressed.chunks(chunk_bytes).collect()
            };
            let chunk_count = chunks.len().max(1) as u16;

            let mut link = EncryptedPeerLink::new(pending.cipher);
            let _ = link.ordered.record_recv(reliable_seq, Vec::new());

            let welcome_msg = encode_server_welcome(
                client_id,
                entity_id,
                self.server_tick,
                self.config.tick_rate_hz,
                self.world.world_seed,
                &token,
            );
            link.queue_reliable_ordered(welcome_msg);

            for (idx, chunk) in chunks.iter().enumerate() {
                let msg = encode_snapshot_chunk(
                    snapshot_id,
                    self.server_tick,
                    idx as u16,
                    chunk_count,
                    raw_len as u32,
                    chunk,
                );
                link.queue_reliable_bulk(msg);
            }

            let known_actors: HashSet<u32> = self.world.actors.keys().copied().collect();
            self.session_to_peer.insert(session_id, src);
            self.clients.insert(
                src,
                ConnectedClient {
                    client_id,
                    entity_id,
                    player_name: player_name.to_string(),
                    privileged,
                    link,
                    last_input_tick: 0,
                    pending_inputs: VecDeque::new(),
                    input_budget: 2,
                    pending_vehicle_drive: None,
                    rpc_budget: MAX_RPC_BURST,
                    rejected_rpc_strikes: 0,
                    overflowed: false,
                    last_fire_ms: 0,
                    confirmed_server_tick: self.server_tick,
                    sent_baselines: VecDeque::new(),
                    known_actors,
                    scheduler: RelevancyScheduler::default(),
                    awaiting_snapshot_id: Some(snapshot_id),
                    buffered_events: Vec::new(),
                },
            );
            return;
        }

        let Some(&expected_peer) = self.session_to_peer.get(&session_id) else {
            self.rejected_packets += 1;
            return;
        };
        if expected_peer != src {
            self.rejected_packets += 1;
            return;
        }

        let messages = {
            let Some(client) = self.clients.get_mut(&src) else {
                self.rejected_packets += 1;
                return;
            };
            match client.link.receive_encrypted(packet_nonce, ct) {
                Ok(msgs) => msgs,
                Err(_) => {
                    self.rejected_packets += 1;
                    return;
                }
            }
        };

        let mut client_left = false;
        let mut disconnect_reason = None;
        let mut rpcs_to_run: Vec<(u32, ClientRpc)> = Vec::new();
        let mut completed_snapshot: Option<u32> = None;

        if let Some(client) = self.clients.get_mut(&src) {
            for (_ch, payload) in messages {
                let Some(&tag) = payload.first() else {
                    continue;
                };
                match tag {
                    MSG_INPUT_CMD => {
                        if payload.len() < 1 + 4 + 29 + 1 {
                            continue;
                        }
                        let last_srv_tick =
                            u32::from_le_bytes(payload[1..5].try_into().unwrap());
                        if last_srv_tick <= self.server_tick
                            && last_srv_tick > client.confirmed_server_tick
                        {
                            client.confirmed_server_tick = last_srv_tick;
                            while client
                                .sent_baselines
                                .front()
                                .is_some_and(|(t, _)| *t < client.confirmed_server_tick)
                            {
                                client.sent_baselines.pop_front();
                            }
                        }
                        let mut pos = 5;
                        let Ok(primary) = read_player_input(&payload, &mut pos) else {
                            self.cheat_rejections += 1;
                            continue;
                        };
                        let red_cnt = usize::from(*payload.get(pos).unwrap_or(&0)).min(3);
                        pos += 1;
                        let mut batch = Vec::with_capacity(1 + red_cnt);
                        for _ in 0..red_cnt {
                            if let Ok(r) = read_player_input(&payload, &mut pos) {
                                batch.push(r);
                            }
                        }
                        batch.push(primary);
                        batch.sort_by_key(|i| i.tick);
                        for raw_inp in batch {
                            let Some(clean) = raw_inp.sanitized() else {
                                self.cheat_rejections += 1;
                                continue;
                            };
                            if clean.tick > client.last_input_tick
                                && !client.pending_inputs.iter().any(|q| q.tick == clean.tick)
                            {
                                if client.pending_inputs.len() >= MAX_CLIENT_PENDING_INPUTS {
                                    client.pending_inputs.pop_front();
                                }
                                client.pending_inputs.push_back(clean);
                            }
                        }
                    }
                    MSG_CLIENT_RPC => {
                        if payload.len() < 6 {
                            self.rejected_packets += 1;
                            continue;
                        }
                        let rpc_id = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                        let mut pos = 5;
                        match ClientRpc::decode(&payload, &mut pos) {
                            Ok(rpc) => rpcs_to_run.push((rpc_id, rpc)),
                            Err(_) => {
                                self.rejected_packets += 1;
                                self.cheat_rejections += 1;
                            }
                        }
                    }
                    MSG_SNAPSHOT_COMPLETE => {
                        if payload.len() >= 9 {
                            let snap_id = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                            completed_snapshot = Some(snap_id);
                        }
                    }
                    MSG_DISCONNECT => {
                        client_left = true;
                    }
                    _ => {}
                }
            }
        }

        let mut snapshot_completed = false;
        if let Some(snap_id) = completed_snapshot {
            if let Some(client) = self.clients.get_mut(&src) {
                if client.awaiting_snapshot_id == Some(snap_id) {
                    client.awaiting_snapshot_id = None;
                    let buffered = std::mem::take(&mut client.buffered_events);
                    for ev in buffered {
                        if !client.link.queue_reliable_ordered(encode_server_event_msg(&ev)) {
                            client.overflowed = true;
                            break;
                        }
                    }
                    snapshot_completed = true;
                }
            }
        }
        if snapshot_completed {
            self.send_actor_snapshots(true);
        }

        if !rpcs_to_run.is_empty() {
            let (cid, eid, priv_flag) = match self.clients.get(&src) {
                Some(c) => (c.client_id, c.entity_id, c.privileged),
                None => return,
            };
            for (rpc_id, rpc) in rpcs_to_run {
                let rate_ok = if let Some(client) = self.clients.get_mut(&src) {
                    if client.rpc_budget > 0 {
                        client.rpc_budget -= 1;
                        true
                    } else {
                        false
                    }
                } else {
                    break;
                };
                let res = if !rate_ok {
                    Err("rpc rate limit exceeded".to_string())
                } else {
                    self.execute_rpc(Some(src), cid, eid, priv_flag, rpc)
                };
                let (accepted, reason) = match res {
                    Ok(()) => (true, String::new()),
                    Err(msg) => {
                        self.cheat_rejections += 1;
                        (false, msg)
                    }
                };
                if let Some(client) = self.clients.get_mut(&src) {
                    if !accepted {
                        client.rejected_rpc_strikes = client.rejected_rpc_strikes.saturating_add(1);
                        if client.rejected_rpc_strikes >= MAX_REJECTED_RPC_STRIKES {
                            disconnect_reason.get_or_insert(if rate_ok {
                                EtasDisconnectReason::Kicked
                            } else {
                                EtasDisconnectReason::RateLimit
                            });
                        }
                    }
                    let ack = ServerEvent::RpcAck {
                        rpc_id,
                        accepted,
                        reason,
                    };
                    if !client.link.queue_reliable_ordered(encode_server_event_msg(&ack)) {
                        client.overflowed = true;
                    }
                }
            }
        }

        if self.clients.get(&src).is_some_and(|c| c.overflowed) {
            disconnect_reason.get_or_insert(EtasDisconnectReason::Overflow);
        }
        if client_left || disconnect_reason.is_some() {
            self.disconnect_client_peer(src, disconnect_reason);
        }
    }

    fn execute_rpc(
        &mut self,
        caller_peer: Option<PeerId>,
        client_id: u32,
        entity_id: u32,
        is_privileged: bool,
        rpc: ClientRpc,
    ) -> Result<(), String> {
        match rpc {
            ClientRpc::PlaceWorldObject(mut rec) => {
                if rec.object_id == 0 {
                    return Err("object_id must be non-zero".to_string());
                }
                if self.world.world_objects.contains_key(&rec.object_id) {
                    return Err("object_id already exists; overwrite denied".to_string());
                }
                if self.world.world_objects.len() >= self.config.max_world_objects_total {
                    return Err("global world object cap exceeded".to_string());
                }
                // Validate coordinates within world bounds and valid non-zero HP.
                if rec.pos_mm.iter().any(|&c| !(-WORLD_BOUNDS_MM..=WORLD_BOUNDS_MM).contains(&c)) {
                    return Err("world object position out of world bounds".to_string());
                }
                if rec.hp_q == 0 || rec.hp_q > 10_000 {
                    return Err("world object HP out of valid range (1..=10000)".to_string());
                }
                let caller_ip = caller_peer.and_then(|p| self.transport.peer_ip(p));
                if !is_privileged {
                    let owned_count = self
                        .world
                        .world_objects
                        .values()
                        .filter(|o| o.owner_client == client_id)
                        .count();
                    if owned_count >= self.config.max_world_objects_per_client {
                        return Err("per-client world object cap exceeded".to_string());
                    }
                    // Allow multiple players behind one NAT/loopback IP while still capping
                    // reconnect-spam from a single IP to a bounded multiple of the per-client cap.
                    if let Some(ip) = caller_ip {
                        let ip_cap = self.config.max_world_objects_per_client.saturating_mul(8);
                        let ip_count = self.object_owner_ip.values().filter(|&&o| o == ip).count();
                        if ip_count >= ip_cap {
                            return Err("per-source world object cap exceeded".to_string());
                        }
                    }
                }
                rec.owner_client = client_id;
                rec.flags |= WORLD_OBJ_FLAG_ALIVE;
                rec.revision = self.server_tick.max(1);
                self.world.world_objects.insert(rec.object_id, rec);
                if let Some(ip) = caller_ip {
                    self.object_owner_ip.insert(rec.object_id, ip);
                }
                self.pending_world_obj_ops.push(WorldObjectOp::Upsert(rec));
                Ok(())
            }
            ClientRpc::DestroyWorldObject { object_id } => {
                let Some(existing) = self.world.world_objects.get(&object_id) else {
                    return Err("object not found".to_string());
                };
                if existing.owner_client != client_id && !is_privileged {
                    return Err("permission denied: cannot destroy unowned world object".to_string());
                }
                self.world.world_objects.remove(&object_id);
                self.object_owner_ip.remove(&object_id);
                self.pending_world_obj_ops.push(WorldObjectOp::Destroy {
                    object_id,
                    revision: self.server_tick.max(1),
                });
                Ok(())
            }
            ClientRpc::DamageWorldObject {
                object_id,
                damage_q,
            } => {
                let rec = self
                    .world
                    .world_objects
                    .get_mut(&object_id)
                    .ok_or_else(|| "object not found".to_string())?;
                if rec.owner_client != client_id && !is_privileged {
                    return Err("permission denied: cannot damage unowned world object".to_string());
                }
                rec.hp_q = rec.hp_q.saturating_sub(damage_q);
                rec.revision = self.server_tick.max(1);
                if rec.hp_q == 0 {
                    self.world.world_objects.remove(&object_id);
                    self.object_owner_ip.remove(&object_id);
                    self.pending_world_obj_ops.push(WorldObjectOp::Destroy {
                        object_id,
                        revision: self.server_tick.max(1),
                    });
                } else {
                    rec.flags |= WORLD_OBJ_FLAG_DAMAGED;
                    let hp_q = rec.hp_q;
                    let flags = rec.flags;
                    self.pending_world_obj_ops.push(WorldObjectOp::PatchHpFlags {
                        object_id,
                        hp_q,
                        flags,
                        revision: self.server_tick.max(1),
                    });
                }
                Ok(())
            }
            ClientRpc::InventoryTransaction(tx) => {
                let deltas = self
                    .world
                    .apply_inventory_tx(client_id, is_privileged, &tx)
                    .map_err(|e| e.to_string())?;
                for delta in deltas {
                    let private_owner = if delta.private {
                        Some(delta.owner_client)
                    } else {
                        None
                    };
                    let ev = ServerEvent::InventoryDelta {
                        server_tick: self.server_tick,
                        delta,
                    };
                    if let Some(owner) = private_owner {
                        self.send_reliable_event_to_client(owner, ev);
                    } else {
                        self.broadcast_reliable_event(ev);
                    }
                }
                Ok(())
            }
            ClientRpc::SetWorldFlag { key, value } => {
                if !is_privileged && !self.config.allow_client_world_rpcs {
                    return Err("authority denied for SetWorldFlag".to_string());
                }
                if key.len() > 64 {
                    return Err("world flag key exceeds 64 bytes".to_string());
                }
                if let crate::net_replication::FlagValue::Text(ref s) = value {
                    if s.len() > 256 {
                        return Err("world flag text exceeds 256 bytes".to_string());
                    }
                }
                self.world.world_flags.flags.insert(key.clone(), value.clone());
                self.broadcast_reliable_event(ServerEvent::WorldFlagSet {
                    server_tick: self.server_tick,
                    key,
                    value,
                });
                Ok(())
            }
            ClientRpc::UpdateQuest { quest_id, state } => {
                if !is_privileged && !self.config.allow_client_world_rpcs {
                    return Err("authority denied for UpdateQuest".to_string());
                }
                if quest_id.len() > 64 {
                    return Err("quest_id exceeds 64 bytes".to_string());
                }
                self.world.world_flags.quests.insert(quest_id.clone(), state);
                self.broadcast_reliable_event(ServerEvent::QuestUpdated {
                    server_tick: self.server_tick,
                    quest_id,
                    state,
                });
                Ok(())
            }
            ClientRpc::SetWeather {
                preset_id,
                rain_q,
                fog_q,
                wind_speed_cms,
                weather_seed,
            } => {
                if !is_privileged && !self.config.allow_client_world_rpcs {
                    return Err("authority denied for SetWeather".to_string());
                }
                self.world.weather.preset_id = preset_id;
                self.world.weather.target_preset_id = preset_id;
                self.world.weather.rain_q = rain_q.min(10_000);
                self.world.weather.fog_q = fog_q.min(10_000);
                self.world.weather.wind_speed_cms = wind_speed_cms;
                self.world.weather.weather_seed = weather_seed;
                self.world.weather.revision = self.world.weather.revision.wrapping_add(1);
                self.broadcast_reliable_event(ServerEvent::WeatherClockUpdate {
                    server_tick: self.server_tick,
                    state: self.world.weather,
                });
                Ok(())
            }
            ClientRpc::EnterVehicle {
                vehicle_id,
                seat_index,
            } => {
                self.world
                    .enter_vehicle_seat(entity_id, vehicle_id, seat_index)
                    .map_err(|e| e.to_string())?;
                if let Some(v) = self.world.vehicles.get(&vehicle_id).cloned() {
                    self.broadcast_reliable_event(ServerEvent::VehicleState {
                        server_tick: self.server_tick,
                        vehicle: v,
                    });
                }
                Ok(())
            }
            ClientRpc::ExitVehicle => {
                let Some((vid, _)) = self.world.exit_vehicle_seat(entity_id) else {
                    return Err("actor not in a vehicle".to_string());
                };
                if let Some(v) = self.world.vehicles.get(&vid).cloned() {
                    self.broadcast_reliable_event(ServerEvent::VehicleState {
                        server_tick: self.server_tick,
                        vehicle: v,
                    });
                }
                Ok(())
            }
            ClientRpc::VehicleDrive {
                vehicle_id,
                throttle,
                steer,
            } => {
                if !throttle.is_finite() || !steer.is_finite() {
                    return Err("non-finite vehicle input".to_string());
                }
                let throttle = throttle.clamp(-1.0, 1.0);
                let steer = steer.clamp(-1.0, 1.0);
                let v = self
                    .world
                    .vehicles
                    .get(&vehicle_id)
                    .ok_or_else(|| "vehicle not found".to_string())?;
                if v.driver_entity_id() != Some(entity_id) && !is_privileged {
                    return Err("only driver may steer vehicle".to_string());
                }
                if let Some(peer) = caller_peer {
                    // The latest drive input replaces any already queued for this tick.
                    if let Some(c) = self.clients.get_mut(&peer) {
                        c.pending_vehicle_drive = Some((vehicle_id, throttle, steer));
                    }
                } else if let Some(v) = self.world.vehicles.get_mut(&vehicle_id) {
                    step_vehicle_kinematics(v, throttle, steer, self.tick_dt);
                    let cloned = v.clone();
                    self.world.sync_vehicle_passengers();
                    self.broadcast_reliable_event(ServerEvent::VehicleState {
                        server_tick: self.server_tick,
                        vehicle: cloned,
                    });
                }
                Ok(())
            }
            ClientRpc::WeaponFire {
                origin_m,
                dir,
                max_range_m,
                claimed_rewind_ms,
            } => {
                let now_ms = self.current_sim_time_ms();
                if let Some(c) = self.clients.values_mut().find(|c| c.client_id == client_id) {
                    if now_ms < c.last_fire_ms.saturating_add(50) {
                        return Err("fire rate limit exceeded".to_string());
                    }
                    c.last_fire_ms = now_ms;
                }
                let claimed_origin = Vec3::from_array(origin_m);
                let raw_dir = Vec3::from_array(dir);
                if !claimed_origin.is_finite()
                    || !raw_dir.is_finite()
                    || !max_range_m.is_finite()
                    || !claimed_rewind_ms.is_finite()
                    || raw_dir.length_squared() < 1e-6
                {
                    return Err("non-finite or zero weapon fire vector".to_string());
                }
                let dir_norm = raw_dir.normalize();
                // Server derives authoritative pawn eye origin and verifies claim within tolerance.
                let shooter = self
                    .world
                    .actors
                    .get(&entity_id)
                    .ok_or_else(|| "shooter actor not found".to_string())?;
                let auth_eye = shooter.pos_m() + Vec3::new(0.0, 1.5, 0.0);
                if (claimed_origin - auth_eye).length() > MAX_FIRE_ORIGIN_TOLERANCE_M {
                    return Err("weapon fire origin outside authoritative pawn tolerance".to_string());
                }
                let range = max_range_m.clamp(0.1, 500.0);
                let clamped_rewind_ms = claimed_rewind_ms.clamp(0.0, 200.0);
                let now_ns = (now_ms as i64).saturating_mul(1_000_000);
                let rewind_ns = (clamped_rewind_ms * 1_000_000.0).round() as i64;
                let claimed_ns = now_ns.saturating_sub(rewind_ns);

                // Raycast candidate target at ETAS-clamped rewind window, then judge through
                // `EtasServerEngine` (4ms judging window, 200ms rewind cap, out-of-play voiding).
                let candidate_hit = self.lag_comp.raycast_rewound(
                    entity_id,
                    claimed_origin,
                    dir_norm,
                    range,
                    now_ms,
                    clamped_rewind_ms,
                );
                let dir_milli = [
                    (dir_norm.x * 1000.0).round() as i64,
                    (dir_norm.y * 1000.0).round() as i64,
                    (dir_norm.z * 1000.0).round() as i64,
                ];
                // Sync shooter's authoritative eye/origin onto EtasTimeline at `now_ns` so the ETAS
                // causal judge evaluates the ray-capsule test from the exact validated origin.
                let origin_mm = meters_to_mm(claimed_origin);
                self.etas_engine.spawn_entity(
                    entity_id,
                    EventTime::new(now_ns),
                    PosMm::new(
                        i64::from(origin_mm[0]),
                        i64::from(origin_mm[1]),
                        i64::from(origin_mm[2]),
                    ),
                    VelMmS::default(),
                );
                let atk_seq = self.server_tick.wrapping_mul(16).wrapping_add(client_id);
                let atk_pkt = EtasInputPacket {
                    client_id,
                    entity_id,
                    seq: atk_seq,
                    claimed_time: ClaimedTime::new(claimed_ns),
                    action: EtasClientAction::Fire {
                        view_time: ViewTime::new(claimed_ns),
                        target_entity: candidate_hit.map_or(0, |h| h.target_id),
                        aim_dir_mm: dir_milli,
                    },
                };
                self.etas_engine.ingest_packet(WireTime::new(now_ns), atk_pkt);
                let verdicts = self.etas_engine.resolve_up_to(EventTime::new(now_ns));
                let attack_verdict = verdicts.iter().find(|r| {
                    r.key.client_id == client_id && r.entity_id == entity_id && r.key.seq == atk_seq
                });
                if let Some(v) = attack_verdict {
                    if !v.applied {
                        return Err("attack voided by ETAS causal judge (out-of-play)".to_string());
                    }
                }

                // Strictly require ETAS judge confirmation: if the judge reports no hit, apply nothing.
                let hit_info = attack_verdict
                    .and_then(|v| v.hit_target)
                    .map(|target_id| (target_id, clamped_rewind_ms));

                if let Some((target_id, rewound_ms)) = hit_info {
                    let damage_tenths = 200u16;
                    let mut updated_ai = None;
                    assert!(
                        !self.world.actors.contains_key(&target_id)
                            || !self.world.ai_entities.contains_key(&target_id),
                        "AI and actor share entity ID {target_id}"
                    );
                    if let Some(target) = self.world.actors.get_mut(&target_id) {
                        target.hp_tenths = target.hp_tenths.saturating_sub(damage_tenths);
                        target.revision = target.revision.wrapping_add(1);
                        if target.hp_tenths == 0 {
                            self.etas_engine
                                .mark_out_of_play(target_id, EventTime::new(now_ns));
                        }
                    } else if let Some(ai) = self.world.ai_entities.get_mut(&target_id) {
                        ai.hp_tenths = ai.hp_tenths.saturating_sub(damage_tenths);
                        if ai.hp_tenths == 0 {
                            ai.state = 5;
                            self.etas_engine
                                .mark_out_of_play(target_id, EventTime::new(now_ns));
                        }
                        ai.revision = ai.revision.wrapping_add(1);
                        updated_ai = Some(*ai);
                    }
                    if let Some(ai_state) = updated_ai {
                        self.broadcast_reliable_event(ServerEvent::AiBatch {
                            server_tick: self.server_tick,
                            entities: vec![ai_state],
                        });
                    }
                    self.broadcast_reliable_event(ServerEvent::HitConfirmed {
                        server_tick: self.server_tick,
                        shooter_id: entity_id,
                        target_id,
                        rewound_ms,
                        damage_tenths,
                    });
                }
                Ok(())
            }
            ClientRpc::SetCustomComponent {
                entity_id: target_eid,
                type_id,
                payload,
            } => {
                if payload.len() > MAX_CUSTOM_COMPONENT_BYTES {
                    return Err("custom component payload exceeds 1024-byte cap".to_string());
                }
                let Some(def) = self.world.schema.get(type_id).cloned() else {
                    return Err("unregistered custom component type_id".to_string());
                };
                if !is_privileged {
                    let Some(actor) = self.world.actors.get(&target_eid) else {
                        return Err("target entity not found".to_string());
                    };
                    if actor.owner_client != client_id {
                        return Err(
                            "permission denied: SetCustomComponent requires entity ownership"
                                .to_string(),
                        );
                    }
                }
                let target_pos = self
                    .world
                    .actors
                    .get(&target_eid)
                    .map_or(Vec3::ZERO, ReplicatedActor::pos_m);
                let entry = CustomComponentEntry {
                    entity_id: target_eid,
                    type_id,
                    owner_client: client_id,
                    revision: self.server_tick.max(1),
                    payload,
                };
                self.world
                    .custom_components
                    .insert((target_eid, type_id), entry.clone());
                let ev = ServerEvent::CustomComponentUpdate {
                    server_tick: self.server_tick,
                    entry,
                };
                if def.owner_only {
                    self.send_reliable_event_to_client(client_id, ev);
                } else {
                    let encoded = encode_server_event_msg(&ev);
                    let radius = def.relevancy_radius_m.min(self.config.interest_radius_m);
                    for client in self.clients.values_mut() {
                        let obs_pos = self
                            .world
                            .actors
                            .get(&client.entity_id)
                            .map_or(Vec3::ZERO, ReplicatedActor::pos_m);
                        if client.client_id != client_id && (obs_pos - target_pos).length() > radius
                        {
                            continue;
                        }
                        if client.awaiting_snapshot_id.is_some() {
                            if client.buffered_events.len() < MAX_BUFFERED_EVENTS {
                                client.buffered_events.push(ev.clone());
                            } else {
                                client.overflowed = true;
                            }
                        } else if !client.link.queue_reliable_ordered(encoded.clone()) {
                            client.overflowed = true;
                        }
                    }
                }
                Ok(())
            }
        }
    }

    fn broadcast_reliable_event(&mut self, event: ServerEvent) {
        let encoded = encode_server_event_msg(&event);
        for client in self.clients.values_mut() {
            if client.awaiting_snapshot_id.is_some() {
                if client.buffered_events.len() < MAX_BUFFERED_EVENTS {
                    client.buffered_events.push(event.clone());
                } else {
                    client.overflowed = true;
                }
            } else if !client.link.queue_reliable_ordered(encoded.clone()) {
                client.overflowed = true;
            }
        }
    }

    fn send_reliable_event_to_client(&mut self, target_client_id: u32, event: ServerEvent) {
        let encoded = encode_server_event_msg(&event);
        for client in self.clients.values_mut() {
            if client.client_id == target_client_id {
                if client.awaiting_snapshot_id.is_some() {
                    if client.buffered_events.len() < MAX_BUFFERED_EVENTS {
                        client.buffered_events.push(event.clone());
                    } else {
                        client.overflowed = true;
                    }
                } else if !client.link.queue_reliable_ordered(encoded.clone()) {
                    client.overflowed = true;
                }
            }
        }
    }

    fn send_actor_snapshots(&mut self, force_full: bool) {
        let peers: Vec<PeerId> = self.clients.keys().copied().collect();
        let mtu = self.transport.mtu().min(ETAS_MAX_MTU);
        for peer in peers {
            let Some(client) = self.clients.get_mut(&peer) else {
                continue;
            };
            if client.awaiting_snapshot_id.is_some() {
                continue;
            }
            let observer_pos = self
                .world
                .actors
                .get(&client.entity_id)
                .map_or(Vec3::ZERO, ReplicatedActor::pos_m);

            let candidates: Vec<ReplicationCandidate> = self
                .world
                .actors
                .values()
                .map(|a| ReplicationCandidate {
                    entity_id: a.entity_id,
                    pos_m: a.pos_m(),
                    owner_client: a.owner_client,
                    owner_only: false,
                    relevancy_radius_m: self.config.interest_radius_m,
                    base_priority: if a.entity_id == client.entity_id {
                        4.0
                    } else {
                        1.0
                    },
                    dirty: true,
                })
                .collect();

            let visible_ids = client.scheduler.select_for_tick(
                client.client_id,
                observer_pos,
                &candidates,
                self.config.max_actors_per_snapshot,
            );
            let visible_set: HashSet<u32> = visible_ids.iter().copied().collect();

            let exited: Vec<u32> = client
                .known_actors
                .iter()
                .copied()
                .filter(|id| !visible_set.contains(id) && *id != client.entity_id)
                .collect();
            if !exited.is_empty() {
                for id in &exited {
                    client.known_actors.remove(id);
                }
                let ev = ServerEvent::ActorDespawn {
                    server_tick: self.server_tick,
                    entity_ids: exited,
                };
                client.link.queue_reliable_ordered(encode_server_event_msg(&ev));
            }

            let base_opt = if !force_full && client.confirmed_server_tick < self.server_tick {
                client
                    .sent_baselines
                    .iter()
                    .find(|(t, _)| *t == client.confirmed_server_tick)
            } else {
                None
            };

            let mut full_actors = Vec::new();
            let mut deltas = Vec::new();
            let mut current_map = HashMap::with_capacity(visible_ids.len());

            for &eid in &visible_ids {
                let Some(&cur) = self.world.actors.get(&eid) else {
                    continue;
                };
                current_map.insert(eid, cur);
                client.known_actors.insert(eid);
                if let Some((_, base_map)) = base_opt {
                    if let Some(prev) = base_map.get(&eid) {
                        if let Some(d) = ActorDelta::encode_diff(prev, &cur) {
                            deltas.push(d);
                        }
                    } else {
                        full_actors.push(cur);
                    }
                } else {
                    full_actors.push(cur);
                }
            }

            let base_tick = base_opt.map_or(0, |(t, _)| *t);
            let world_time_ms = self.world.weather.world_time_ms;
            let payload = encode_actor_delta_packet(
                self.server_tick,
                base_tick,
                client.last_input_tick,
                world_time_ms,
                &full_actors,
                &deltas,
            );
            if payload.len() + 68 <= mtu {
                let _ = client.link.send_unreliable(&mut self.transport, peer, payload);
            } else {
                for chunk in full_actors.chunks(16) {
                    let p = encode_actor_delta_packet(
                        self.server_tick,
                        0,
                        client.last_input_tick,
                        world_time_ms,
                        chunk,
                        &[],
                    );
                    let _ = client.link.send_unreliable(&mut self.transport, peer, p);
                }
                for chunk in deltas.chunks(24) {
                    let p = encode_actor_delta_packet(
                        self.server_tick,
                        base_tick,
                        client.last_input_tick,
                        world_time_ms,
                        &[],
                        chunk,
                    );
                    let _ = client.link.send_unreliable(&mut self.transport, peer, p);
                }
            }

            if let Some(last) = client.sent_baselines.back_mut() {
                if last.0 == self.server_tick {
                    last.1 = current_map;
                } else {
                    client.sent_baselines.push_back((self.server_tick, current_map));
                }
            } else {
                client.sent_baselines.push_back((self.server_tick, current_map));
            }
            while client.sent_baselines.len() > 64 {
                client.sent_baselines.pop_front();
            }
        }
    }

    fn cleanup_disconnected_actor(&mut self, entity_id: u32) {
        if let Some((vid, _)) = self.world.exit_vehicle_seat(entity_id) {
            if let Some(v) = self.world.vehicles.get(&vid).cloned() {
                self.broadcast_reliable_event(ServerEvent::VehicleState {
                    server_tick: self.server_tick,
                    vehicle: v,
                });
            }
        }
        self.world.actors.remove(&entity_id);
        self.broadcast_reliable_event(ServerEvent::ActorDespawn {
            server_tick: self.server_tick,
            entity_ids: vec![entity_id],
        });
    }

    fn disconnect_client_peer(&mut self, peer: PeerId, reason: Option<EtasDisconnectReason>) {
        if self.remove_client_session(peer, reason) {
            self.transport.disconnect_peer(peer);
        }
    }

    fn remove_client_session(
        &mut self,
        peer: PeerId,
        reason: Option<EtasDisconnectReason>,
    ) -> bool {
        let Some(mut c) = self.clients.remove(&peer) else {
            return false;
        };
        if let Some(reason) = reason {
            let _ = c.link.send_unreliable(
                &mut self.transport,
                peer,
                vec![MSG_DISCONNECT, reason as u8],
            );
        }
        self.session_to_peer.remove(&c.link.cipher.session_id());
        let _ = &c.player_name;
        self.etas_engine.timeline.remove_entity(c.entity_id);
        self.etas_engine.clear_out_of_play(c.entity_id);
        self.cleanup_disconnected_actor(c.entity_id);
        true
    }

    fn check_peer_timeouts(&mut self) {
        self.pending_handshakes
            .retain(|_, p| p.created_at.elapsed() < Duration::from_secs(10));
        let timed_out: Vec<PeerId> = self
            .clients
            .iter()
            .filter_map(|(&peer, c)| {
                if c.link.last_heard.elapsed() >= Duration::from_millis(PEER_TIMEOUT_MS) {
                    Some(peer)
                } else {
                    None
                }
            })
            .collect();
        for peer in timed_out {
            self.disconnect_client_peer(peer, Some(EtasDisconnectReason::Timeout));
        }
    }

    fn pump_all_clients(&mut self) {
        let overflowed_peers: Vec<PeerId> = self
            .clients
            .iter()
            .filter_map(|(&peer, c)| if c.overflowed { Some(peer) } else { None })
            .collect();
        for peer in overflowed_peers {
            self.disconnect_client_peer(peer, Some(EtasDisconnectReason::Overflow));
        }
        let peers: Vec<PeerId> = self.clients.keys().copied().collect();
        for peer in peers {
            if let Some(client) = self.clients.get_mut(&peer) {
                client.link.pump_outgoing(&mut self.transport, peer);
            }
        }
    }
}

// ============================================================================
// 5. Unified ETAS v12 Client
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtasClientState {
    HandshakingHello,
    HandshakingAuth,
    ReceivingSnapshot,
    Connected,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EtasLateJoinStats {
    pub handshake_ms: f64,
    pub snapshot_transfer_ms: f64,
    pub total_late_join_ms: f64,
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
    pub chunk_count: u16,
}

#[derive(Clone)]
pub struct EtasClientConfig {
    pub session_key: [u8; 32],
    /// Optional pinned server static X25519 public key (required for public matchmaking servers).
    pub expected_server_pub: Option<[u8; 32]>,
    pub player_name: String,
    pub resume_token: Option<SessionToken>,
}

impl fmt::Debug for EtasClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EtasClientConfig")
            .field("session_key", &"[REDACTED]")
            .field("expected_server_pub", &self.expected_server_pub)
            .field("player_name", &self.player_name)
            .field("has_resume_token", &self.resume_token.is_some())
            .finish()
    }
}

struct SnapshotReassembly {
    snapshot_id: u32,
    baseline_tick: u32,
    chunk_count: u16,
    raw_len: usize,
    chunks: BTreeMap<u16, Vec<u8>>,
}

/// Encrypted client speaking ETAS v12 exclusively over any pluggable [`EtasTransport`].
pub struct EtasClient<T: EtasTransport> {
    transport: T,
    server_peer: PeerId,
    session_secret: SessionSecret,
    expected_server_pub: Option<[u8; 32]>,
    player_name: String,
    resume_token: Option<SessionToken>,
    state: EtasClientState,
    disconnect_reason: Option<EtasDisconnectReason>,
    started_at: Instant,
    handshake_done_at: Option<Instant>,
    last_hello_sent: Instant,
    auth_sent_at: Option<Instant>,
    last_verified_hello_wire: Vec<u8>,
    client_nonce: [u8; 32],
    /// Ephemeral X25519 private key; zeroized and dropped immediately after DH completes.
    client_eph_priv: Option<SessionSecret>,
    client_eph_pub: [u8; 32],
    retry_cookie: [u8; 32],
    link: Option<EncryptedPeerLink>,
    pub client_id: u32,
    pub local_entity_id: u32,
    pub server_tick: u32,
    pub tick_dt: f32,
    pub world: ReplicatedWorldState,
    pub late_join_stats: Option<EtasLateJoinStats>,
    pub rpc_results: HashMap<u32, (bool, String)>,
    pub hits_confirmed: Vec<(u32, u32, f32)>,
    next_rpc_id: u32,
    unacked_inputs: VecDeque<PlayerInputCmd>,
    recent_inputs: VecDeque<PlayerInputCmd>,
    auth_actor_history: HashMap<u32, VecDeque<(u32, ReplicatedActor)>>,
    snapshot_buf: Option<SnapshotReassembly>,
}

impl<T: EtasTransport> EtasClient<T> {
    pub fn connect(mut transport: T, server_peer: PeerId, config: EtasClientConfig) -> Self {
        let _ = transport.open_peer(server_peer);
        transport.mark_peer_verified(server_peer);
        let client_nonce = random_bytes_32();
        let eph_priv_bytes = random_bytes_32();
        let client_eph_pub = x25519_public_key(&eph_priv_bytes);
        let client_eph_priv = Some(SessionSecret::from_bytes(eph_priv_bytes));
        let session_secret = SessionSecret::from_bytes(config.session_key);
        let safe_name = truncate_utf8(&config.player_name, 48).to_string();

        let hello = EtasHelloPacket {
            protocol_version: ETAS_PROTOCOL_VERSION,
            client_nonce,
            client_eph_pub,
            cookie: [0u8; 32],
            player_name: safe_name.clone(),
        };
        let wire = hello.encode(session_secret.as_bytes());
        let _ = transport.send_datagram(server_peer, TransportChannelHint::Control, &wire);

        let now = Instant::now();
        Self {
            transport,
            server_peer,
            session_secret,
            expected_server_pub: config.expected_server_pub,
            player_name: safe_name,
            resume_token: config.resume_token,
            state: EtasClientState::HandshakingHello,
            disconnect_reason: None,
            started_at: now,
            handshake_done_at: None,
            last_hello_sent: now,
            auth_sent_at: None,
            last_verified_hello_wire: Vec::new(),
            client_nonce,
            client_eph_priv,
            client_eph_pub,
            retry_cookie: [0u8; 32],
            link: None,
            client_id: 0,
            local_entity_id: 0,
            server_tick: 0,
            tick_dt: 1.0 / 60.0,
            world: ReplicatedWorldState::default(),
            late_join_stats: None,
            rpc_results: HashMap::new(),
            hits_confirmed: Vec::new(),
            next_rpc_id: 1,
            unacked_inputs: VecDeque::with_capacity(128),
            recent_inputs: VecDeque::with_capacity(8),
            auth_actor_history: HashMap::new(),
            snapshot_buf: None,
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn state(&self) -> EtasClientState {
        self.state
    }

    /// Reason supplied by the server, if a disconnect message was received.
    pub fn disconnect_reason(&self) -> Option<EtasDisconnectReason> {
        self.disconnect_reason
    }

    pub fn is_connected(&self) -> bool {
        self.state == EtasClientState::Connected
    }

    pub fn session_token(&self) -> Option<&SessionToken> {
        self.resume_token.as_ref()
    }

    pub fn rtt_ms(&self) -> f32 {
        self.link.as_ref().map_or(0.0, |l| l.srtt_ms)
    }

    pub fn bandwidth_stats(&self) -> BandwidthStats {
        self.transport.bandwidth_snapshot()
    }

    pub fn has_pending_reliable(&self) -> bool {
        self.link
            .as_ref()
            .is_some_and(EncryptedPeerLink::has_pending_reliable)
    }

    pub fn world_hash(&self) -> [u8; 32] {
        self.world.world_hash()
    }

    pub fn world_hash_hex(&self) -> String {
        self.world.world_hash_hex()
    }

    pub fn send_input(&mut self, mut input: PlayerInputCmd) {
        if self.state != EtasClientState::Connected {
            return;
        }
        if input.claimed_time_ms == 0 {
            input.claimed_time_ms = self.world.weather.world_time_ms;
        }
        let Some(clean) = input.sanitized() else {
            return;
        };
        if let Some(actor) = self.world.actors.get_mut(&self.local_entity_id) {
            step_player_kinematics(actor, &clean, self.tick_dt, 6.0);
        }
        if self.unacked_inputs.len() >= 128 {
            self.unacked_inputs.pop_front();
        }
        self.unacked_inputs.push_back(clean);

        let redundant: Vec<PlayerInputCmd> =
            self.recent_inputs.iter().rev().take(3).copied().collect();
        if self.recent_inputs.len() >= 4 {
            self.recent_inputs.pop_front();
        }
        self.recent_inputs.push_back(clean);

        if let Some(link) = self.link.as_mut() {
            let payload = encode_input_cmd(&clean, &redundant, self.server_tick);
            let _ = link.send_unreliable(&mut self.transport, self.server_peer, payload);
        }
    }

    pub fn send_rpc(&mut self, rpc: ClientRpc) -> u32 {
        let rpc_id = self.next_rpc_id;
        self.next_rpc_id = self.next_rpc_id.wrapping_add(1).max(1);
        if let Some(link) = self.link.as_mut() {
            link.queue_reliable_ordered(encode_client_rpc_msg(rpc_id, &rpc));
        }
        rpc_id
    }

    pub fn disconnect(&mut self) {
        if let Some(link) = self.link.as_mut() {
            // Reason code 0 denotes a voluntary client departure.
            let _ = link.send_unreliable(
                &mut self.transport,
                self.server_peer,
                vec![MSG_DISCONNECT, 0],
            );
        }
        self.transport.disconnect_peer(self.server_peer);
        self.state = EtasClientState::Disconnected;
    }

    pub fn poll(&mut self) -> usize {
        if self.state == EtasClientState::Disconnected {
            let _ = self.transport.poll_events();
            return 0;
        }

        if self.state == EtasClientState::HandshakingAuth
            && self
                .auth_sent_at
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS))
        {
            // ClientAuth timed out or was rejected by server: reset cleanly to HandshakingHello
            // with fresh ephemeral keys and nonce so the client can retry instead of sticking.
            self.reset_handshake_to_hello();
        }

        if self.state == EtasClientState::HandshakingHello {
            let retry_interval = if self.retry_cookie == [0u8; 32] {
                Duration::from_millis(220)
            } else {
                Duration::from_millis(400)
            };
            if self.last_hello_sent.elapsed() >= retry_interval {
                // If we already sent a cookie-bearing Hello and timed out waiting for the
                // server's Challenge (e.g. Challenge dropped under WAN packet loss), rotate
                // `client_nonce` and clear `retry_cookie` so the server's hello-replay filter
                // never blocks legitimate recovery.
                if self.retry_cookie != [0u8; 32] {
                    self.client_nonce = random_bytes_32();
                    self.retry_cookie = [0u8; 32];
                }
                let hello = EtasHelloPacket {
                    protocol_version: ETAS_PROTOCOL_VERSION,
                    client_nonce: self.client_nonce,
                    client_eph_pub: self.client_eph_pub,
                    cookie: self.retry_cookie,
                    player_name: self.player_name.clone(),
                };
                let wire = hello.encode(self.session_secret.as_bytes());
                let _ = self
                    .transport
                    .send_datagram(self.server_peer, TransportChannelHint::Control, &wire);
                self.last_hello_sent = Instant::now();
            }
        }

        let mtu = self.transport.mtu().min(ETAS_MAX_MTU);
        let events = self.transport.poll_events();
        let mut processed = 0usize;
        for ev in events {
            match ev {
                EtasTransportEvent::Datagram { from, payload } => {
                    if from != self.server_peer || payload.len() > mtu || payload.len() < 9 {
                        continue;
                    }
                    if self.handle_datagram(&payload) {
                        processed += 1;
                    }
                }
                EtasTransportEvent::PeerConnected(_) => {}
                EtasTransportEvent::PeerDisconnected { peer, .. } => {
                    if peer == self.server_peer {
                        self.state = EtasClientState::Disconnected;
                    }
                }
            }
        }

        if let Some(link) = self.link.as_mut() {
            if self.state == EtasClientState::Connected
                && !self.unacked_inputs.is_empty()
                && link.last_sent.elapsed() >= Duration::from_millis(60)
            {
                if let Some(&latest) = self.unacked_inputs.back() {
                    let redundant: Vec<PlayerInputCmd> = self
                        .recent_inputs
                        .iter()
                        .rev()
                        .filter(|i| i.tick != latest.tick)
                        .take(3)
                        .copied()
                        .collect();
                    let payload = encode_input_cmd(&latest, &redundant, self.server_tick);
                    let _ = link.send_unreliable(&mut self.transport, self.server_peer, payload);
                }
            }
            link.pump_outgoing(&mut self.transport, self.server_peer);
        }
        processed
    }

    /// Reset a stalled or rejected handshake cleanly back to `HandshakingHello` with fresh keys.
    pub fn reset_handshake_to_hello(&mut self) {
        self.client_nonce = random_bytes_32();
        let eph_priv_bytes = random_bytes_32();
        self.client_eph_pub = x25519_public_key(&eph_priv_bytes);
        self.client_eph_priv = Some(SessionSecret::from_bytes(eph_priv_bytes));
        self.retry_cookie = [0u8; 32];
        self.last_verified_hello_wire.clear();
        self.link = None;
        self.auth_sent_at = None;
        self.disconnect_reason = None;
        self.state = EtasClientState::HandshakingHello;
        let hello = EtasHelloPacket {
            protocol_version: ETAS_PROTOCOL_VERSION,
            client_nonce: self.client_nonce,
            client_eph_pub: self.client_eph_pub,
            cookie: [0u8; 32],
            player_name: self.player_name.clone(),
        };
        let wire = hello.encode(self.session_secret.as_bytes());
        let _ = self
            .transport
            .send_datagram(self.server_peer, TransportChannelHint::Control, &wire);
        self.last_hello_sent = Instant::now();
    }

    fn handle_datagram(&mut self, bytes: &[u8]) -> bool {
        if bytes[0..4] != ETAS_WIRE_MAGIC {
            return false;
        }
        let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if ver != ETAS_PROTOCOL_VERSION {
            return false;
        }
        match bytes[8] {
            PKT_KIND_COOKIE_RETRY => {
                if self.state != EtasClientState::HandshakingHello {
                    return false;
                }
                let Ok(retry) = EtasCookieRetryPacket::decode(bytes) else {
                    return false;
                };
                if !ct_eq(&retry.client_nonce, &self.client_nonce) {
                    return false;
                }
                self.retry_cookie = retry.cookie;
                let hello = EtasHelloPacket {
                    protocol_version: ETAS_PROTOCOL_VERSION,
                    client_nonce: self.client_nonce,
                    client_eph_pub: self.client_eph_pub,
                    cookie: self.retry_cookie,
                    player_name: self.player_name.clone(),
                };
                let wire = hello.encode(self.session_secret.as_bytes());
                self.last_verified_hello_wire = wire.clone();
                let _ = self
                    .transport
                    .send_datagram(self.server_peer, TransportChannelHint::Control, &wire);
                self.last_hello_sent = Instant::now();
                true
            }
            PKT_KIND_SERVER_CHALLENGE => {
                if self.state != EtasClientState::HandshakingHello {
                    return false;
                }
                let Ok(ch) = EtasChallengePacket::decode_and_verify(
                    bytes,
                    self.session_secret.as_bytes(),
                    &self.client_nonce,
                ) else {
                    return false;
                };
                // Verify pinned server static X25519 identity key in constant time when configured.
                if let Some(expected_pub) = self.expected_server_pub {
                    if !ct_eq(&expected_pub, &ch.server_static_pub) {
                        return false;
                    }
                }
                let Some(eph_priv) = self.client_eph_priv.take() else {
                    return false;
                };
                let Ok(dh_ee) = x25519_diffie_hellman(eph_priv.as_bytes(), &ch.server_eph_pub)
                else {
                    return false;
                };
                let server_static_pub = self.expected_server_pub.unwrap_or(ch.server_static_pub);
                let Ok(dh_es) = x25519_diffie_hellman(eph_priv.as_bytes(), &server_static_pub)
                else {
                    return false;
                };
                // `eph_priv` (`SessionSecret`) is dropped and zeroized right here!
                drop(eph_priv);

                let transcript_hash = sha256_transcript(&[&self.last_verified_hello_wire, bytes]);
                let cipher = SessionCipher::derive(
                    true,
                    self.session_secret.as_bytes(),
                    &dh_ee,
                    &dh_es,
                    &server_static_pub,
                    &self.client_nonce,
                    &ch.server_nonce,
                    ch.session_id,
                    &transcript_hash,
                );
                let mut link = EncryptedPeerLink::new(cipher);
                let auth = encode_client_auth(
                    &ch.cookie,
                    &self.player_name,
                    self.resume_token.as_ref(),
                );
                link.queue_reliable_ordered(auth);
                link.pump_outgoing(&mut self.transport, self.server_peer);
                self.link = Some(link);
                self.auth_sent_at = Some(Instant::now());
                self.state = EtasClientState::HandshakingAuth;
                true
            }
            PKT_KIND_ENCRYPTED => {
                let Ok((session_id, packet_nonce, ct)) = unwrap_encrypted_packet(bytes) else {
                    return false;
                };
                let Some(link) = self.link.as_mut() else {
                    return false;
                };
                if link.cipher.session_id() != session_id {
                    return false;
                }
                let Ok(messages) = link.receive_encrypted(packet_nonce, ct) else {
                    return false;
                };
                for (_ch, payload) in messages {
                    self.handle_app_message(&payload);
                }
                true
            }
            _ => false,
        }
    }

    fn record_auth_actor(&mut self, tick: u32, actor: ReplicatedActor) {
        let hist = self.auth_actor_history.entry(actor.entity_id).or_default();
        hist.push_back((tick, actor));
        while hist.len() > 64 {
            hist.pop_front();
        }
    }

    fn auth_actor_at(&self, entity_id: u32, tick: u32) -> Option<ReplicatedActor> {
        let hist = self.auth_actor_history.get(&entity_id)?;
        hist.iter()
            .rev()
            .find(|(t, _)| *t == tick)
            .map(|(_, a)| *a)
    }

    fn reconcile_local_actor(&mut self, acked_input_tick: u32, mut auth: ReplicatedActor) {
        while self
            .unacked_inputs
            .front()
            .is_some_and(|i| i.tick <= acked_input_tick)
        {
            self.unacked_inputs.pop_front();
        }
        for inp in &self.unacked_inputs {
            step_player_kinematics(&mut auth, inp, self.tick_dt, 6.0);
        }
        self.world.actors.insert(auth.entity_id, auth);
    }

    fn handle_app_message(&mut self, payload: &[u8]) {
        let Some(&tag) = payload.first() else {
            return;
        };
        if self.state == EtasClientState::Disconnected && tag != MSG_DISCONNECT {
            return;
        }
        match tag {
            MSG_DISCONNECT => {
                self.disconnect_reason = payload
                    .get(1)
                    .copied()
                    .and_then(EtasDisconnectReason::from_code);
                self.state = EtasClientState::Disconnected;
            }
            MSG_SERVER_WELCOME => {
                if payload.len() < 1 + 4 + 4 + 4 + 4 + 8 + 2 {
                    return;
                }
                self.client_id = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                self.local_entity_id = u32::from_le_bytes(payload[5..9].try_into().unwrap());
                self.server_tick = u32::from_le_bytes(payload[9..13].try_into().unwrap());
                let tick_hz = f32::from_le_bytes(payload[13..17].try_into().unwrap());
                if tick_hz.is_finite() && tick_hz >= 10.0 {
                    self.tick_dt = 1.0 / tick_hz;
                }
                let world_seed = u64::from_le_bytes(payload[17..25].try_into().unwrap());
                self.world.world_seed = world_seed;
                let tok_len = usize::from(u16::from_le_bytes([payload[25], payload[26]]));
                if 27 + tok_len <= payload.len() {
                    if let Ok((tok, _)) = SessionToken::decode(&payload[27..27 + tok_len]) {
                        self.resume_token = Some(tok);
                    }
                }
                self.handshake_done_at = Some(Instant::now());
                self.auth_sent_at = None;
                if self.state == EtasClientState::HandshakingAuth {
                    self.state = EtasClientState::ReceivingSnapshot;
                }
            }
            MSG_SNAPSHOT_CHUNK => {
                if payload.len() < 19 {
                    return;
                }
                let snapshot_id = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                let baseline_tick = u32::from_le_bytes(payload[5..9].try_into().unwrap());
                let chunk_idx = u16::from_le_bytes(payload[9..11].try_into().unwrap());
                let chunk_count = u16::from_le_bytes(payload[11..13].try_into().unwrap());
                let raw_len = u32::from_le_bytes(payload[13..17].try_into().unwrap()) as usize;
                let data_len = usize::from(u16::from_le_bytes([payload[17], payload[18]]));
                if chunk_count == 0 || chunk_idx >= chunk_count || 19 + data_len > payload.len() {
                    return;
                }
                let entry = self.snapshot_buf.get_or_insert_with(|| SnapshotReassembly {
                    snapshot_id,
                    baseline_tick,
                    chunk_count,
                    raw_len,
                    chunks: BTreeMap::new(),
                });
                if entry.snapshot_id != snapshot_id {
                    *entry = SnapshotReassembly {
                        snapshot_id,
                        baseline_tick,
                        chunk_count,
                        raw_len,
                        chunks: BTreeMap::new(),
                    };
                }
                entry
                    .chunks
                    .entry(chunk_idx)
                    .or_insert_with(|| payload[19..19 + data_len].to_vec());

                if entry.chunks.len() == usize::from(entry.chunk_count) {
                    let reassembled = self.snapshot_buf.take().unwrap();
                    let mut compressed = Vec::new();
                    for chunk in reassembled.chunks.values() {
                        compressed.extend_from_slice(chunk);
                    }
                    let compressed_len = compressed.len();
                    if let Ok(decoded_world) =
                        ReplicatedWorldState::decode_compressed_snapshot(&compressed)
                    {
                        self.world = decoded_world;
                        self.server_tick = self.server_tick.max(reassembled.baseline_tick);
                        let actors_copy: Vec<ReplicatedActor> =
                            self.world.actors.values().copied().collect();
                        for a in actors_copy {
                            self.record_auth_actor(reassembled.baseline_tick, a);
                        }
                        let now = Instant::now();
                        let hs_ms = self.handshake_done_at.map_or(0.0, |t| {
                            t.duration_since(self.started_at).as_secs_f64() * 1000.0
                        });
                        let total_ms = now.duration_since(self.started_at).as_secs_f64() * 1000.0;
                        self.late_join_stats = Some(EtasLateJoinStats {
                            handshake_ms: hs_ms,
                            snapshot_transfer_ms: (total_ms - hs_ms).max(0.0),
                            total_late_join_ms: total_ms,
                            raw_bytes: reassembled.raw_len,
                            compressed_bytes: compressed_len,
                            chunk_count: reassembled.chunk_count,
                        });
                        self.state = EtasClientState::Connected;
                        if let Some(link) = self.link.as_mut() {
                            link.queue_reliable_ordered(encode_snapshot_complete(
                                reassembled.snapshot_id,
                                reassembled.baseline_tick,
                            ));
                        }
                    }
                }
            }
            MSG_ACTOR_DELTA_SNAPSHOT => {
                if self.state != EtasClientState::Connected || payload.len() < 23 {
                    return;
                }
                let server_tick = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                let base_tick = u32::from_le_bytes(payload[5..9].try_into().unwrap());
                let acked_input_tick = u32::from_le_bytes(payload[9..13].try_into().unwrap());
                let world_time_ms = u64::from_le_bytes(payload[13..21].try_into().unwrap());
                let mut pos = 21;
                let full_cnt = usize::from(u16::from_le_bytes([payload[pos], payload[pos + 1]]));
                pos += 2;
                if server_tick < self.server_tick {
                    return;
                }
                self.world.weather.world_time_ms = world_time_ms;
                for _ in 0..full_cnt {
                    let Ok(actor) = read_actor(payload, &mut pos) else {
                        return;
                    };
                    self.record_auth_actor(server_tick, actor);
                    if actor.entity_id == self.local_entity_id {
                        self.reconcile_local_actor(acked_input_tick, actor);
                    } else {
                        self.world.actors.insert(actor.entity_id, actor);
                    }
                }
                if pos + 2 > payload.len() {
                    return;
                }
                let delta_cnt = usize::from(u16::from_le_bytes([payload[pos], payload[pos + 1]]));
                pos += 2;
                for _ in 0..delta_cnt {
                    let Ok(delta) = ActorDelta::read_from(payload, &mut pos) else {
                        return;
                    };
                    let base = self
                        .auth_actor_at(delta.entity_id, base_tick)
                        .or_else(|| self.world.actors.get(&delta.entity_id).copied());
                    if let Some(b) = base {
                        let updated = delta.apply(&b);
                        self.record_auth_actor(server_tick, updated);
                        if updated.entity_id == self.local_entity_id {
                            self.reconcile_local_actor(acked_input_tick, updated);
                        } else {
                            self.world.actors.insert(updated.entity_id, updated);
                        }
                    }
                }
                self.server_tick = self.server_tick.max(server_tick);
            }
            MSG_SERVER_EVENT => {
                let mut pos = 1;
                let Ok(ev) = ServerEvent::decode(payload, &mut pos) else {
                    return;
                };
                match ev {
                    ServerEvent::RpcAck {
                        rpc_id,
                        accepted,
                        reason,
                    } => {
                        self.rpc_results.insert(rpc_id, (accepted, reason));
                    }
                    ServerEvent::WorldObjectBatch { ops, .. } => {
                        for op in ops {
                            self.world.apply_world_object_op(op);
                        }
                    }
                    ServerEvent::InventoryDelta { delta, .. } => {
                        self.world.apply_inventory_delta(&delta);
                    }
                    ServerEvent::WorldFlagSet { key, value, .. } => {
                        self.world.world_flags.flags.insert(key, value);
                    }
                    ServerEvent::QuestUpdated {
                        quest_id, state, ..
                    } => {
                        self.world.world_flags.quests.insert(quest_id, state);
                    }
                    ServerEvent::WeatherClockUpdate { state, .. } => {
                        self.world.weather = state;
                    }
                    ServerEvent::VehicleState { vehicle, .. } => {
                        self.world.vehicles.insert(vehicle.vehicle_id, vehicle);
                        self.world.sync_vehicle_passengers();
                    }
                    ServerEvent::AiBatch { entities, .. } => {
                        for ai in entities {
                            self.world.ai_entities.insert(ai.ai_id, ai);
                        }
                    }
                    ServerEvent::ActorSpawn { server_tick, actor } => {
                        self.record_auth_actor(server_tick, actor);
                        self.world.actors.insert(actor.entity_id, actor);
                    }
                    ServerEvent::ActorDespawn { entity_ids, .. } => {
                        for id in entity_ids {
                            if id != self.local_entity_id {
                                self.world.actors.remove(&id);
                                self.auth_actor_history.remove(&id);
                            }
                        }
                    }
                    ServerEvent::HitConfirmed {
                        shooter_id,
                        target_id,
                        rewound_ms,
                        ..
                    } => {
                        self.hits_confirmed.push((shooter_id, target_id, rewound_ms));
                    }
                    ServerEvent::CustomComponentUpdate { entry, .. } => {
                        self.world
                            .custom_components
                            .insert((entry.entity_id, entry.type_id), entry);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Helper to construct a static world object record for ETAS v12 replication.
pub fn make_etas_world_object(
    object_id: u64,
    sector_id: u16,
    kind_id: u16,
    tier: u8,
    pos_m: Vec3,
) -> WorldObjectRecord {
    WorldObjectRecord {
        object_id,
        sector_id,
        kind_id,
        tier,
        flags: WORLD_OBJ_FLAG_ALIVE,
        pos_mm: meters_to_mm(pos_m),
        rot_yaw_q: 0,
        hp_q: 1000,
        owner_client: 0,
        revision: 1,
    }
}

// ============================================================================
// 6. Single Runtime Integration Hook (EtasRuntimeHook)
// ============================================================================

#[derive(Clone, Debug, Default)]
pub struct EtasFrameInput {
    pub move_x: f32,
    pub move_z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub sprint: bool,
    pub rpcs: Vec<ClientRpc>,
}

#[derive(Clone, Debug)]
pub struct EtasSceneSyncReport {
    pub role: &'static str,
    pub connected: bool,
    pub server_tick: u32,
    pub local_entity_id: u32,
    pub actor_count: usize,
    pub object_count: usize,
    pub world_hash_hex: String,
    pub rtt_ms: f32,
    pub tx_bps: f64,
    pub rx_bps: f64,
    pub late_join_ms: Option<f64>,
}

enum EtasRole<T: EtasTransport> {
    ListenServer(Box<EtasServer<T>>),
    DedicatedServer(Box<EtasServer<T>>),
    Client(Box<EtasClient<T>>),
}

/// Single per-tick ETAS v12 runtime hook for `aether-player`, `aether-host`, and editor PIE.
/// Generic over any [`EtasTransport`] (defaults to [`UdpTransport`]; supports future Steam/EOS relays).
pub struct EtasRuntimeHook<T: EtasTransport = UdpTransport> {
    role: EtasRole<T>,
    local_input_tick: u32,
    actor_entities: BTreeMap<u32, EntityId>,
    object_entities: BTreeMap<u64, EntityId>,
    vehicle_entities: BTreeMap<u32, EntityId>,
    ai_entities: BTreeMap<u32, EntityId>,
    last_weather_revision: u32,
}

impl EtasRuntimeHook<UdpTransport> {
    pub fn listen_server(
        bind_addr: SocketAddr,
        session_key: [u8; 32],
        host_player_name: impl Into<String>,
        allow_client_world_rpcs: bool,
    ) -> Result<Self, String> {
        let transport = UdpTransport::bind(bind_addr)
            .map_err(|e| format!("ETAS listen server bind {bind_addr}: {e}"))?;
        Ok(Self::listen_server_with_transport(
            transport,
            session_key,
            host_player_name,
            allow_client_world_rpcs,
        ))
    }

    pub fn dedicated_server(
        bind_addr: SocketAddr,
        session_key: [u8; 32],
        allow_client_world_rpcs: bool,
    ) -> Result<Self, String> {
        let transport = UdpTransport::bind(bind_addr)
            .map_err(|e| format!("ETAS dedicated server bind {bind_addr}: {e}"))?;
        Ok(Self::dedicated_server_with_transport(
            transport,
            session_key,
            allow_client_world_rpcs,
        ))
    }

    pub fn client(
        server_addr: SocketAddr,
        session_key: [u8; 32],
        player_name: impl Into<String>,
    ) -> Result<Self, String> {
        Self::client_pinned(server_addr, session_key, None, player_name)
    }

    pub fn client_pinned(
        server_addr: SocketAddr,
        session_key: [u8; 32],
        expected_server_pub: Option<[u8; 32]>,
        player_name: impl Into<String>,
    ) -> Result<Self, String> {
        let bind_addr: SocketAddr = if server_addr.is_ipv6() {
            "[::]:0".parse().unwrap()
        } else {
            "0.0.0.0:0".parse().unwrap()
        };
        let mut transport = UdpTransport::bind(bind_addr)
            .map_err(|e| format!("ETAS client UDP bind {bind_addr}: {e}"))?;
        let server_peer = transport.register_peer(server_addr);
        Ok(Self::client_with_transport(
            transport,
            server_peer,
            EtasClientConfig {
                session_key,
                expected_server_pub,
                player_name: player_name.into(),
                resume_token: None,
            },
        ))
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        match &self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => {
                s.transport().local_addr().ok()
            }
            EtasRole::Client(_) => None,
        }
    }
}

impl<T: EtasTransport> EtasRuntimeHook<T> {
    pub fn listen_server_with_transport(
        transport: T,
        session_key: [u8; 32],
        host_player_name: impl Into<String>,
        allow_client_world_rpcs: bool,
    ) -> Self {
        let mut cfg = EtasServerConfig::listen(session_key, host_player_name);
        cfg.allow_client_world_rpcs = allow_client_world_rpcs;
        let mut server = EtasServer::new(transport, cfg);
        server
            .world
            .inventories
            .insert(1, ReplicatedInventory::new_shared(1, 24));
        Self::from_role(EtasRole::ListenServer(Box::new(server)))
    }

    pub fn dedicated_server_with_transport(
        transport: T,
        session_key: [u8; 32],
        allow_client_world_rpcs: bool,
    ) -> Self {
        let mut cfg = EtasServerConfig::dedicated(session_key);
        cfg.allow_client_world_rpcs = allow_client_world_rpcs;
        let mut server = EtasServer::new(transport, cfg);
        server
            .world
            .inventories
            .insert(1, ReplicatedInventory::new_shared(1, 24));
        Self::from_role(EtasRole::DedicatedServer(Box::new(server)))
    }

    pub fn client_with_transport(
        transport: T,
        server_peer: PeerId,
        config: EtasClientConfig,
    ) -> Self {
        let client = EtasClient::connect(transport, server_peer, config);
        Self::from_role(EtasRole::Client(Box::new(client)))
    }

    pub fn static_public_key(&self) -> Option<[u8; 32]> {
        match &self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => Some(s.static_public_key()),
            EtasRole::Client(_) => None,
        }
    }

    pub fn server_tick(&self) -> u32 {
        match &self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => s.server_tick,
            EtasRole::Client(c) => c.server_tick,
        }
    }

    pub fn resend_actor_snapshots(&mut self) {
        match &mut self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => s.resend_actor_snapshots(),
            EtasRole::Client(_) => {}
        }
    }

    fn from_role(role: EtasRole<T>) -> Self {
        Self {
            role,
            local_input_tick: 0,
            actor_entities: BTreeMap::new(),
            object_entities: BTreeMap::new(),
            vehicle_entities: BTreeMap::new(),
            ai_entities: BTreeMap::new(),
            last_weather_revision: 0,
        }
    }

    pub fn world(&self) -> &ReplicatedWorldState {
        match &self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => &s.world,
            EtasRole::Client(c) => &c.world,
        }
    }

    pub fn disconnect_reason(&self) -> Option<EtasDisconnectReason> {
        match &self.role {
            EtasRole::Client(c) => c.disconnect_reason(),
            _ => None,
        }
    }

    pub fn disconnect(&mut self) {
        if let EtasRole::Client(c) = &mut self.role {
            c.disconnect();
        }
    }

    pub fn flush_weather_now(&mut self) {
        if let EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) = &mut self.role {
            s.flush_weather_now();
        }
    }

    pub fn pump_network_only(&mut self) {
        match &mut self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => s.pump_network_only(),
            EtasRole::Client(c) => {
                c.poll();
            }
        }
    }

    pub fn seed_from_scene(&mut self, scene: &UnifiedScene) -> usize {
        let mut seeded = 0usize;
        if let EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) = &mut self.role {
            for ent in scene.entities.values() {
                if !ent.network.as_ref().is_some_and(|n| n.replicated) {
                    continue;
                }
                let pos = Vec3::new(
                    ent.world_matrix[3][0],
                    ent.world_matrix[3][1],
                    ent.world_matrix[3][2],
                );
                let obj_id = ent.id.0.max(1);
                s.world
                    .world_objects
                    .insert(obj_id, make_etas_world_object(obj_id, 0, 1, 1, pos));
                seeded += 1;
            }
        }
        seeded
    }

    pub fn tick_scene(
        &mut self,
        dt_s: f32,
        input: EtasFrameInput,
        scene: &mut UnifiedScene,
    ) -> Result<EtasSceneSyncReport, String> {
        self.local_input_tick = self.local_input_tick.wrapping_add(1).max(1);
        let cmd = PlayerInputCmd {
            tick: self.local_input_tick,
            move_x: input.move_x,
            move_z: input.move_z,
            yaw: input.yaw,
            pitch: input.pitch,
            jump: input.jump,
            sprint: input.sprint,
            claimed_time_ms: 0,
        };

        match &mut self.role {
            EtasRole::ListenServer(srv) => {
                srv.submit_local_host_input(cmd);
                for rpc in input.rpcs {
                    let _ = srv.submit_authoritative_rpc(rpc);
                }
                srv.advance(dt_s);
            }
            EtasRole::DedicatedServer(srv) => {
                for rpc in input.rpcs {
                    let _ = srv.submit_authoritative_rpc(rpc);
                }
                srv.advance(dt_s);
            }
            EtasRole::Client(cli) => {
                cli.poll();
                if cli.is_connected() {
                    cli.send_input(cmd);
                    for rpc in input.rpcs {
                        cli.send_rpc(rpc);
                    }
                    cli.poll();
                }
            }
        }

        let world_snapshot = self.world().clone();
        self.project_world_to_scene(&world_snapshot, scene);

        let report = match &self.role {
            EtasRole::ListenServer(s) => {
                let bw = s.bandwidth_stats();
                EtasSceneSyncReport {
                    role: "etas_listen_server",
                    connected: true,
                    server_tick: s.server_tick,
                    local_entity_id: s.host_entity_id().unwrap_or(0),
                    actor_count: s.world.actors.len(),
                    object_count: s.world.world_objects.len(),
                    world_hash_hex: s.world.world_hash_hex(),
                    rtt_ms: 0.0,
                    tx_bps: bw.tx_bytes_per_sec(),
                    rx_bps: bw.rx_bytes_per_sec(),
                    late_join_ms: Some(0.0),
                }
            }
            EtasRole::DedicatedServer(s) => {
                let bw = s.bandwidth_stats();
                EtasSceneSyncReport {
                    role: "etas_dedicated_server",
                    connected: true,
                    server_tick: s.server_tick,
                    local_entity_id: 0,
                    actor_count: s.world.actors.len(),
                    object_count: s.world.world_objects.len(),
                    world_hash_hex: s.world.world_hash_hex(),
                    rtt_ms: 0.0,
                    tx_bps: bw.tx_bytes_per_sec(),
                    rx_bps: bw.rx_bytes_per_sec(),
                    late_join_ms: None,
                }
            }
            EtasRole::Client(c) => {
                let bw = c.bandwidth_stats();
                EtasSceneSyncReport {
                    role: "etas_client",
                    connected: c.is_connected(),
                    server_tick: c.server_tick,
                    local_entity_id: c.local_entity_id,
                    actor_count: c.world.actors.len(),
                    object_count: c.world.world_objects.len(),
                    world_hash_hex: c.world_hash_hex(),
                    rtt_ms: c.rtt_ms(),
                    tx_bps: bw.tx_bytes_per_sec(),
                    rx_bps: bw.rx_bytes_per_sec(),
                    late_join_ms: c.late_join_stats.map(|s| s.total_late_join_ms),
                }
            }
        };
        Ok(report)
    }

    fn project_world_to_scene(&mut self, world: &ReplicatedWorldState, scene: &mut UnifiedScene) {
        let active_actors: BTreeSet<u32> = world.actors.keys().copied().collect();
        let stale_actors: Vec<u32> = self
            .actor_entities
            .keys()
            .copied()
            .filter(|id| !active_actors.contains(id))
            .collect();
        for id in stale_actors {
            if let Some(eid) = self.actor_entities.remove(&id) {
                scene.delete(eid);
            }
        }
        for (&aid, actor) in &world.actors {
            let eid = *self.actor_entities.entry(aid).or_insert_with(|| {
                let mat = scene.alloc_material(format!("EtasActorMat_{aid}"));
                if let Some(m) = scene.materials.get_mut(&mat) {
                    m.base_color = [0.20, 0.78, 0.95, 1.0];
                    m.roughness = 0.3;
                }
                let e = scene.spawn(format!("EtasActor_{aid}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    ent.transform.scale = [0.7, 1.7, 0.7];
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:cube".to_string(),
                        ..Default::default()
                    });
                    ent.material = Some(mat);
                }
                e
            });
            if let Some(ent) = scene.entities.get_mut(&eid) {
                let p = actor.pos_m();
                ent.transform.translation = [p.x, p.y + 0.85, p.z];
            }
        }

        let active_objs: BTreeSet<u64> = world.world_objects.keys().take(256).copied().collect();
        let stale_objs: Vec<u64> = self
            .object_entities
            .keys()
            .copied()
            .filter(|id| !active_objs.contains(id))
            .collect();
        for id in stale_objs {
            if let Some(eid) = self.object_entities.remove(&id) {
                scene.delete(eid);
            }
        }
        for &oid in &active_objs {
            if let Some(obj) = world.world_objects.get(&oid) {
                let eid = *self.object_entities.entry(oid).or_insert_with(|| {
                    let e = scene.spawn(format!("EtasObject_{oid}"));
                    if let Some(ent) = scene.entities.get_mut(&e) {
                        ent.transform.scale = [1.0, 1.0, 1.0];
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:cube".to_string(),
                            ..Default::default()
                        });
                    }
                    e
                });
                if let Some(ent) = scene.entities.get_mut(&eid) {
                    let p = mm_to_meters(obj.pos_mm);
                    ent.transform.translation = [p.x, p.y + 0.5, p.z];
                }
            }
        }

        let active_vehs: BTreeSet<u32> = world.vehicles.keys().copied().collect();
        let stale_vehs: Vec<u32> = self
            .vehicle_entities
            .keys()
            .copied()
            .filter(|id| !active_vehs.contains(id))
            .collect();
        for id in stale_vehs {
            if let Some(eid) = self.vehicle_entities.remove(&id) {
                scene.delete(eid);
            }
        }
        for (&vid, v) in &world.vehicles {
            let eid = *self.vehicle_entities.entry(vid).or_insert_with(|| {
                let e = scene.spawn(format!("EtasVehicle_{vid}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    ent.transform.scale = [2.0, 1.2, 3.6];
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:cube".to_string(),
                        ..Default::default()
                    });
                }
                e
            });
            if let Some(ent) = scene.entities.get_mut(&eid) {
                let p = mm_to_meters(v.pos_mm);
                ent.transform.translation = [p.x, p.y + 0.6, p.z];
            }
        }

        let active_ai: BTreeSet<u32> = world.ai_entities.keys().copied().collect();
        let stale_ai: Vec<u32> = self
            .ai_entities
            .keys()
            .copied()
            .filter(|id| !active_ai.contains(id))
            .collect();
        for id in stale_ai {
            if let Some(eid) = self.ai_entities.remove(&id) {
                scene.delete(eid);
            }
        }
        for (&ai_id, ai) in &world.ai_entities {
            let eid = *self.ai_entities.entry(ai_id).or_insert_with(|| {
                let e = scene.spawn(format!("EtasAi_{ai_id}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    ent.transform.scale = [0.8, 1.4, 0.8];
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:orb".to_string(),
                        ..Default::default()
                    });
                }
                e
            });
            if let Some(ent) = scene.entities.get_mut(&eid) {
                let p = mm_to_meters(ai.pos_mm);
                ent.transform.translation = [p.x, p.y + 0.7, p.z];
            }
        }

        if world.weather.revision != self.last_weather_revision {
            self.last_weather_revision = world.weather.revision;
            let preset = match world.weather.preset_id {
                0 => WeatherPreset::Clear,
                1 => WeatherPreset::PartlyCloudy,
                2 => WeatherPreset::Overcast,
                3 => WeatherPreset::Rain,
                4 => WeatherPreset::Thunderstorm,
                5 => WeatherPreset::Snow,
                6 => WeatherPreset::Blizzard,
                7 => WeatherPreset::Fog,
                _ => WeatherPreset::Sandstorm,
            };
            let mut ws = scene.weather.to_weather_system();
            ws.target = preset.target_profile();
            ws.current = preset.target_profile();
            scene.weather = WeatherState::from_weather_system(&ws);
        }
    }
}

// ============================================================================
// 7. In-Memory ETAS v12 Simulation Harness (used by aether-host editor sim)
// ============================================================================

/// Result of stepping [`EtasLocalSim`] through real ETAS v12 prediction, authoritative tick,
/// quantized `ActorDelta` roundtrip, 200 ms lag-comp rewind, and interest relevancy.
#[derive(Clone, Debug)]
pub struct EtasLocalSimStep {
    pub current_tick: u32,
    pub replayed_inputs: usize,
    pub local_pos: [f32; 3],
    pub reconstructed_pos: [f32; 3],
    pub rewound_tick: u32,
    pub rewound_pos: Option<[f32; 3]>,
    pub relevant_entities: Vec<u32>,
    pub entity_count: usize,
}

/// Pure ETAS v12 in-memory client+server simulation over [`InMemoryTransport`] for editor tooling
/// (`aether-host`'s `native_netcode_sim`). Uses zero separate wire protocols.
pub struct EtasLocalSim {
    pub server: EtasServer<InMemoryTransport>,
    pub client: EtasClient<InMemoryTransport>,
    input_tick: u32,
}

impl EtasLocalSim {
    pub fn new() -> Self {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let srv_t = net.add_endpoint();
        let srv_peer = srv_t.local_peer_id();
        let mut server = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
        let server_pub = server.static_public_key();
        // Seed a remote NPC actor at (6, 0, -4) for relevancy checks.
        let npc = ReplicatedActor::new_player(99, 0, Vec3::new(6.0, 0.0, -4.0));
        server.world.actors.insert(npc.entity_id, npc);
        server.etas_engine.spawn_entity(
            npc.entity_id,
            EventTime::new(0),
            PosMm::new(
                i64::from(npc.pos_mm[0]),
                i64::from(npc.pos_mm[1]),
                i64::from(npc.pos_mm[2]),
            ),
            VelMmS::default(),
        );
        let mut client = EtasClient::connect(
            net.add_endpoint(),
            srv_peer,
            EtasClientConfig {
                session_key: key,
                expected_server_pub: Some(server_pub),
                player_name: "EditorSim".to_string(),
                resume_token: None,
            },
        );
        for _ in 0..32 {
            server.pump_network_only();
            client.poll();
            if client.is_connected() {
                break;
            }
        }
        Self {
            server,
            client,
            input_tick: 0,
        }
    }

    pub fn step_sim(
        &mut self,
        ticks: u32,
        move_x: f32,
        move_z: f32,
        interest_radius: f32,
    ) -> EtasLocalSimStep {
        let local_id = self.client.local_entity_id.max(1);
        let prev_actor = self
            .server
            .world
            .actors
            .get(&local_id)
            .copied()
            .unwrap_or_else(|| ReplicatedActor::new_player(local_id, 1, Vec3::ZERO));

        let mut rewound_tick = self.server.server_tick;
        let mut rewound_pos = Some(prev_actor.pos_m().to_array());
        let mut replayed_inputs = 0usize;
        let mid_idx = ticks / 2;

        for i in 0..ticks {
            self.input_tick = self.input_tick.wrapping_add(1).max(1);
            self.client.send_input(PlayerInputCmd {
                tick: self.input_tick,
                move_x,
                move_z,
                ..Default::default()
            });
            replayed_inputs += self.client.unacked_inputs.len().max(1);
            self.server.tick_once();
            self.client.poll();
            if i == mid_idx {
                rewound_tick = self.server.server_tick;
                rewound_pos = self
                    .server
                    .world
                    .actors
                    .get(&local_id)
                    .map(|a| a.pos_m().to_array());
            }
        }
        self.server.flush_weather_now();
        for _ in 0..8 {
            self.server.pump_network_only();
            self.client.poll();
        }

        let cur_actor = self
            .server
            .world
            .actors
            .get(&local_id)
            .copied()
            .unwrap_or(prev_actor);
        let reconstructed = ActorDelta::encode_diff(&prev_actor, &cur_actor)
            .map_or(cur_actor, |d| d.apply(&prev_actor));

        let local_pos_v = cur_actor.pos_m();
        let relevant_entities: Vec<u32> = self
            .server
            .world
            .actors
            .values()
            .filter(|a| (a.pos_m() - local_pos_v).length() <= interest_radius)
            .map(|a| a.entity_id)
            .collect();

        EtasLocalSimStep {
            current_tick: self.server.server_tick,
            replayed_inputs,
            local_pos: local_pos_v.to_array(),
            reconstructed_pos: reconstructed.pos_m().to_array(),
            rewound_tick,
            rewound_pos,
            relevant_entities,
            entity_count: self.server.world.actors.len(),
        }
    }
}

impl Default for EtasLocalSim {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_replication::FlagValue;
    use crate::net_sim::MAX_UNVERIFIED_PEERS;
    use std::net::{IpAddr, Ipv4Addr};

    fn lo() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
    }

    fn test_client_config(key: [u8; 32]) -> EtasClientConfig {
        EtasClientConfig {
            session_key: key,
            expected_server_pub: None,
            player_name: "Participant".into(),
            resume_token: None,
        }
    }

    fn finish_join<T: EtasTransport>(server: &mut EtasServer<T>, client: &mut EtasClient<T>) {
        for _ in 0..25 {
            server.pump_network_only();
            client.poll();
            if client.is_connected() {
                return;
            }
        }
        assert!(client.is_connected());
    }

    #[test]
    fn failed_pending_authentication_preserves_the_join() {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let transport = net.add_endpoint();
        let server_peer = transport.local_peer_id();
        let mut server = EtasServer::new(transport, EtasServerConfig::dedicated(key));
        let mut client =
            EtasClient::connect(net.add_endpoint(), server_peer, test_client_config(key));

        server.pump_network_only();
        client.poll();
        server.pump_network_only();
        let session = *server.pending_handshakes.keys().next().unwrap();
        let Entry::Occupied(entry) = server.pending_handshakes.entry(session) else {
            panic!("expected pending client");
        };
        assert!(matches!(
            PendingHandshake::authenticate(entry, |_| Err(CryptoError::AuthFailed)),
            Err(CryptoError::AuthFailed)
        ));
        assert_eq!(server.pending_handshakes.len(), 1);
        finish_join(&mut server, &mut client);
    }

    #[test]
    fn retry_cookie_binds_to_both_ip_and_port() {
        let secret = [7; 32];
        let nonce = [3; 32];
        let bucket = 10;
        let cookie = |address| {
            compute_retry_cookie(&secret, HandshakeSource::Socket(address), &nonce, bucket)
        };
        let original = cookie(SocketAddr::from(([127, 0, 0, 1], 10_000)));
        assert_ne!(original, cookie(SocketAddr::from(([127, 0, 0, 1], 10_001))));
        assert_ne!(original, cookie(SocketAddr::from(([127, 0, 0, 2], 10_000))));
    }

    #[test]
    fn udp_join_survives_unverified_endpoint_churn() {
        let key = random_bytes_32();
        let mut server = EtasServer::new(
            UdpTransport::bind(lo()).unwrap(),
            EtasServerConfig::dedicated(key),
        );
        let address = server.transport().local_addr().unwrap();
        let mut transport = UdpTransport::bind(lo()).unwrap();
        let client_address = transport.local_addr().unwrap();
        let server_peer = transport.register_peer(address);
        let mut client = EtasClient::connect(transport, server_peer, test_client_config(key));

        let mut endpoints = Vec::new();
        for expected_pending in [0, 1] {
            server.pump_network_only();
            assert_eq!(server.pending_handshakes.len(), expected_pending);
            let old_peer = server
                .transport_mut()
                .try_register_peer(client_address)
                .unwrap();
            for _ in 0..=MAX_UNVERIFIED_PEERS {
                let endpoint = UdpTransport::bind(lo()).unwrap();
                server
                    .transport_mut()
                    .try_register_peer(endpoint.local_addr().unwrap())
                    .unwrap();
                endpoints.push(endpoint);
            }
            assert_eq!(server.transport().peer_addr(old_peer), None);
            client.poll();
        }

        finish_join(&mut server, &mut client);
    }

    #[test]
    fn udp_pending_handshakes_share_a_limit_across_ports() {
        let key = random_bytes_32();
        let mut server = EtasServer::new(
            UdpTransport::bind(lo()).unwrap(),
            EtasServerConfig::dedicated(key),
        );
        let address = server.transport().local_addr().unwrap();
        let mut clients = Vec::new();
        for _ in 0..32 {
            let mut transport = UdpTransport::bind(lo()).unwrap();
            let server_peer = transport.register_peer(address);
            let mut client = EtasClient::connect(transport, server_peer, test_client_config(key));
            server.pump_network_only();
            client.poll();
            server.pump_network_only();
            clients.push(client);
        }
        assert_eq!(server.pending_handshakes.len(), 2);
    }

    #[test]
    fn client_exposes_server_timeout_and_overflow_reasons() {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let transport = net.add_endpoint();
        let server_peer = transport.local_peer_id();
        let mut server = EtasServer::new(transport, EtasServerConfig::dedicated(key));

        for reason in [
            EtasDisconnectReason::Timeout,
            EtasDisconnectReason::Overflow,
        ] {
            let mut client =
                EtasClient::connect(net.add_endpoint(), server_peer, test_client_config(key));
            finish_join(&mut server, &mut client);
            let connected = server.clients.values_mut().next().unwrap();
            match reason {
                EtasDisconnectReason::Timeout => {
                    connected.link.last_heard =
                        Instant::now() - Duration::from_millis(PEER_TIMEOUT_MS);
                    server.check_peer_timeouts();
                }
                EtasDisconnectReason::Overflow => {
                    connected.overflowed = true;
                    server.pump_all_clients();
                }
                _ => unreachable!(),
            }
            client.poll();
            assert_eq!(client.state(), EtasClientState::Disconnected);
            assert_eq!(client.disconnect_reason(), Some(reason));
        }
    }

    #[test]
    fn allocated_player_ids_skip_existing_ai_ids() {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let transport = net.add_endpoint();
        let server_peer = transport.local_peer_id();
        let mut server = EtasServer::new(transport, EtasServerConfig::dedicated(key));
        let ai = crate::net_replication::ReplicatedAi::new(1, 1, Vec3::new(0.0, 0.0, 6.0));
        server.world.ai_entities.insert(ai.ai_id, ai);
        let mut client =
            EtasClient::connect(net.add_endpoint(), server_peer, test_client_config(key));
        finish_join(&mut server, &mut client);
        assert_ne!(client.local_entity_id, ai.ai_id);
        for _ in 0..4 {
            server.tick_once();
            client.poll();
        }
        let now = EventTime::from_millis(server.current_sim_time_ms() as i64);
        let timeline = &server.etas_engine.timeline;
        assert_ne!(
            timeline.sample_entity(client.local_entity_id, now).unwrap(),
            timeline.sample_entity(ai.ai_id, now).unwrap()
        );
        let shooter = server.world.actors[&client.local_entity_id];
        let origin = shooter.pos_m() + Vec3::Y * 1.5;
        let ai_target = mm_to_meters(server.world.ai_entities[&ai.ai_id].pos_mm) + Vec3::Y * 0.9;
        let rpc = client.send_rpc(ClientRpc::WeaponFire {
            origin_m: origin.to_array(),
            dir: (ai_target - origin).normalize().to_array(),
            max_range_m: 20.0,
            claimed_rewind_ms: 0.0,
        });
        client.poll();
        server.tick_once();
        client.poll();
        assert!(client.rpc_results[&rpc].0);
        assert!(server.world.ai_entities[&ai.ai_id].hp_tenths < ai.hp_tenths);
        assert_eq!(
            server.world.actors[&client.local_entity_id].hp_tenths,
            shooter.hp_tenths
        );
    }

    #[test]
    fn etas_v12_handshake_rejects_v11_wrong_key_and_tampered_datagrams() {
        let key = random_bytes_32();
        let wrong_key = random_bytes_32();
        let mut srv = EtasServer::new(
            UdpTransport::bind(lo()).unwrap(),
            EtasServerConfig::dedicated(key),
        );
        let addr = srv.transport().local_addr().unwrap();

        let mut bad_t = UdpTransport::bind(lo()).unwrap();
        let bad_srv = bad_t.register_peer(addr);
        let mut bad_client = EtasClient::connect(
            bad_t,
            bad_srv,
            EtasClientConfig {
                session_key: wrong_key,
                expected_server_pub: None,
                player_name: "Mallory".to_string(),
                resume_token: None,
            },
        );

        let mut good_t = UdpTransport::bind(lo()).unwrap();
        let good_srv = good_t.register_peer(addr);
        let mut good_client = EtasClient::connect(
            good_t,
            good_srv,
            EtasClientConfig {
                session_key: key,
                expected_server_pub: Some(srv.static_public_key()),
                player_name: "Alice".to_string(),
                resume_token: None,
            },
        );

        // Send an ETAS v11 ClientHello and raw garbage directly.
        let mut raw = UdpTransport::bind(lo()).unwrap();
        let raw_srv = raw.register_peer(addr);
        let v11_hello = encode_etas_hello_with_version(11, &key, "LegacyV11");
        raw.send_datagram(raw_srv, TransportChannelHint::Control, &v11_hello)
            .unwrap();
        raw.send_datagram(
            raw_srv,
            TransportChannelHint::Control,
            b"GARBAGE_UNAUTHENTICATED_UDP",
        )
        .unwrap();

        for _ in 0..40 {
            srv.tick_once();
            bad_client.poll();
            good_client.poll();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(good_client.is_connected(), "ETAS v12 client must connect");
        assert!(!bad_client.is_connected(), "wrong-key client must be rejected");
        assert_eq!(srv.remote_client_count(), 1);
        assert!(srv.perf_stats().handshake_rejections >= 2);
        assert!(srv.perf_stats().rejected_packets >= 3);
    }

    #[test]
    fn etas_v12_runtime_hook_syncs_listen_server_and_client_scenes() {
        let key = random_bytes_32();
        let mut host_hook = EtasRuntimeHook::listen_server(lo(), key, "Host", true).unwrap();
        let addr = host_hook.local_addr().unwrap();
        let mut guest_hook = EtasRuntimeHook::client(addr, key, "Guest").unwrap();

        let mut host_scene = UnifiedScene::new("HostScene");
        let mut guest_scene = UnifiedScene::new("GuestScene");

        for i in 0..50 {
            let host_in = EtasFrameInput {
                move_x: if i == 25 { 1.0 } else { 0.0 },
                rpcs: if i == 20 {
                    vec![
                        ClientRpc::SetWorldFlag {
                            key: "relay_on".to_string(),
                            value: FlagValue::Bool(true),
                        },
                        ClientRpc::SetWeather {
                            preset_id: 4,
                            rain_q: 9000,
                            fog_q: 2500,
                            wind_speed_cms: 1500,
                            weather_seed: 77,
                        },
                    ]
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            let guest_in = EtasFrameInput {
                move_z: if i == 25 { 1.0 } else { 0.0 },
                ..Default::default()
            };
            let _ = host_hook.tick_scene(1.0 / 60.0, host_in, &mut host_scene).unwrap();
            let _ = guest_hook
                .tick_scene(1.0 / 60.0, guest_in, &mut guest_scene)
                .unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        host_hook.flush_weather_now();
        for _ in 0..20 {
            host_hook.pump_network_only();
            guest_hook.pump_network_only();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert_eq!(host_hook.world().actors.len(), 2);
        assert_eq!(guest_hook.world().actors.len(), 2);
        assert_eq!(
            host_hook.world().world_hash_hex(),
            guest_hook.world().world_hash_hex()
        );
        assert!(guest_scene
            .entities
            .values()
            .any(|e| e.name.starts_with("EtasActor_")));

        // Verify EtasRuntimeHook works identically over InMemoryTransport as well.
        let net = InMemoryNetwork::new();
        let ht = net.add_endpoint();
        let hp = ht.local_peer_id();
        let mut mem_host = EtasRuntimeHook::listen_server_with_transport(ht, key, "MemHost", false);
        let mem_pub = mem_host.static_public_key().unwrap();
        let mut mem_client = EtasRuntimeHook::client_with_transport(
            net.add_endpoint(),
            hp,
            EtasClientConfig {
                session_key: key,
                expected_server_pub: Some(mem_pub),
                player_name: "MemGuest".to_string(),
                resume_token: None,
            },
        );
        let mut s_h = UnifiedScene::new("H");
        let mut s_c = UnifiedScene::new("C");
        for _ in 0..20 {
            let _ = mem_host.tick_scene(1.0 / 60.0, EtasFrameInput::default(), &mut s_h);
            let _ = mem_client.tick_scene(1.0 / 60.0, EtasFrameInput::default(), &mut s_c);
        }
        assert_eq!(mem_host.world().actors.len(), 2);
        assert_eq!(mem_client.world().actors.len(), 2);
    }

    #[test]
    fn reliable_channel_bounds_hostile_and_wraparound_sequences() {
        let mut ordered = ReliableChannelState::new(true);
        let mut unordered = ReliableChannelState::new(false);
        let mut rng: u64 = 0xD1B5_4A32_D192_ED03;
        let hostile_seqs = [
            0u32,
            u32::MAX,
            u32::MAX - 1,
            1_000_000,
            RELIABLE_RECV_WINDOW + 1,
            RELIABLE_RECV_WINDOW + 50,
            2,
            3,
            RELIABLE_RECV_WINDOW,
        ];
        for &seq in &hostile_seqs {
            let _ = ordered.record_recv(seq, vec![0xAA; 16]);
            let _ = unordered.record_recv(seq, vec![0xBB; 16]);
            assert!(ordered.reorder_buf.len() <= RELIABLE_RECV_WINDOW as usize);
            assert!(unordered.seen_unordered.len() <= RELIABLE_RECV_WINDOW as usize);
        }
        // Fuzz 2,000 pseudo-random sequence numbers across the full u32 range and near window edge.
        for i in 0..2_000u32 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let seq = if i % 2 == 0 {
                rng as u32
            } else {
                2 + (rng as u32 % (RELIABLE_RECV_WINDOW * 4))
            };
            let _ = ordered.record_recv(seq, vec![1, 2, 3]);
            let _ = unordered.record_recv(seq, vec![4, 5, 6]);
            assert!(ordered.reorder_buf.len() <= RELIABLE_RECV_WINDOW as usize);
            assert!(unordered.seen_unordered.len() <= RELIABLE_RECV_WINDOW as usize);
        }
        // Queue cap check: send queue never exceeds max_queue.
        for _ in 0..(MAX_ORDERED_SEND_QUEUE + 128) {
            ordered.enqueue(vec![0u8; 8]);
        }
        assert!(ordered.send_queue.len() <= MAX_ORDERED_SEND_QUEUE);
    }
}
