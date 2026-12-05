//! UDP socket abstraction, deterministic network-conditions simulator (latency, jitter, loss,
//! reordering, duplication), and exact wire bandwidth telemetry.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Opaque transport peer identifier (maps to a `SocketAddr` for UDP, a memory endpoint for
/// in-memory tests, or a platform relay peer ID for future Steam/EOS transport backends).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub u64);

/// Delivery hint passed to [`EtasTransport::send_datagram`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportChannelHint {
    Unreliable,
    Reliable,
    Control,
}

/// Transport-level event surfaced to ETAS v12.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EtasTransportEvent {
    Datagram { from: PeerId, payload: Vec<u8> },
    PeerConnected(PeerId),
    PeerDisconnected { peer: PeerId, reason: String },
}

/// Pluggable datagram transport trait carrying ETAS v12 frames.
///
/// Implementations include [`UdpTransport`] (real OS UDP for online matchmaking & dedicated
/// servers), [`SimulatedUdpTransport`] (deterministic latency/jitter/loss simulator over real UDP),
/// [`InMemoryTransport`] (zero-socket test transport), and future Steam/EOS relay backends.
pub trait EtasTransport {
    fn local_peer_id(&self) -> PeerId;
    fn mtu(&self) -> usize;
    /// Open or initiate a logical connection to `peer` (no-op for connectionless UDP; used by
    /// relayed P2P transports such as Steam Networking Sockets or EOS P2P).
    fn open_peer(&mut self, peer: PeerId) -> Result<(), std::io::Error> {
        let _ = peer;
        Ok(())
    }
    fn send_datagram(
        &mut self,
        to: PeerId,
        channel: TransportChannelHint,
        payload: &[u8],
    ) -> Result<usize, std::io::Error>;
    fn poll_events(&mut self) -> Vec<EtasTransportEvent>;
    fn disconnect_peer(&mut self, peer: PeerId);
    /// Promote `peer` from the evictable unverified table into the protected verified peer table
    /// after completing handshake authentication. Default no-op for non-UDP transports.
    fn mark_peer_verified(&mut self, peer: PeerId) {
        let _ = peer;
    }
    /// Return the remote IP address of `peer`, if backed by an IP socket transport.
    fn peer_ip(&self, peer: PeerId) -> Option<IpAddr> {
        self.peer_addr(peer).map(|addr| addr.ip())
    }
    /// Return the remote socket address of `peer`, if backed by an IP socket transport.
    fn peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        let _ = peer;
        None
    }
    fn bandwidth_snapshot(&self) -> BandwidthStats;
}

/// Network impairment parameters applied to outbound datagrams in [`SimulatedUdpSocket`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetConditionProfile {
    /// Base one-way propagation delay in milliseconds (RTT is ~2x when applied on both ends).
    pub one_way_latency_ms: f32,
    /// Symmetric uniform jitter half-range in milliseconds (`[-jitter_ms, +jitter_ms]`).
    pub jitter_ms: f32,
    /// Probability in `[0.0, 1.0]` that an outbound datagram is dropped.
    pub loss_rate: f32,
    /// Probability in `[0.0, 1.0]` that a non-dropped datagram is duplicated.
    pub duplicate_rate: f32,
    /// Probability in `[0.0, 1.0]` that a datagram incurs extra reorder delay (`+15..+45 ms`).
    pub reorder_rate: f32,
    /// Deterministic PRNG seed for reproducible tests.
    pub seed: u64,
}

impl NetConditionProfile {
    /// Zero latency, zero loss.
    pub const fn perfect() -> Self {
        Self {
            one_way_latency_ms: 0.0,
            jitter_ms: 0.0,
            loss_rate: 0.0,
            duplicate_rate: 0.0,
            reorder_rate: 0.0,
            seed: 1,
        }
    }

    /// Typical local network (~4 ms RTT, negligible jitter, 0% loss).
    pub const fn lan(seed: u64) -> Self {
        Self {
            one_way_latency_ms: 2.0,
            jitter_ms: 0.5,
            loss_rate: 0.0,
            duplicate_rate: 0.0,
            reorder_rate: 0.0,
            seed,
        }
    }

    /// Congested mobile link: 60 ms each way, +/- 25 ms jitter, 3% loss, 1% reorder.
    pub const fn mobile(seed: u64) -> Self {
        Self {
            one_way_latency_ms: 60.0,
            jitter_ms: 25.0,
            loss_rate: 0.03,
            duplicate_rate: 0.0,
            reorder_rate: 0.01,
            seed,
        }
    }

    /// Hostile link: 120 ms each way, +/- 40 ms jitter, 15% loss, 2% duplicate, 10% reorder.
    pub const fn harsh(seed: u64) -> Self {
        Self {
            one_way_latency_ms: 120.0,
            jitter_ms: 40.0,
            loss_rate: 0.15,
            duplicate_rate: 0.02,
            reorder_rate: 0.10,
            seed,
        }
    }

    /// Parse a `--net-profile` / console spec. Returns `Ok(None)` for `off`.
    ///
    /// Accepts a preset (`lan`, `wan`, `mobile`, `harsh`) optionally followed by overrides, or a
    /// bare override list: `wan`, `lag=80,jitter=15,loss=3,dup=0.5,reorder=2,seed=9`,
    /// `harsh,loss=25`. `lag` is the one-way delay in ms added to every datagram this process
    /// sends (so round-trip lag is `lag` when only the client emulates, `2*lag` when both do);
    /// `loss`, `dup` and `reorder` are percentages.
    pub fn parse(spec: &str) -> Result<Option<Self>, String> {
        let spec = spec.trim();
        if spec.is_empty() || spec.eq_ignore_ascii_case("off") || spec.eq_ignore_ascii_case("none")
        {
            return Ok(None);
        }
        let mut profile = Self::perfect();
        for (i, part) in spec.split(',').enumerate() {
            let part = part.trim();
            if let Some((k, v)) = part.split_once('=') {
                let val: f32 = v
                    .trim()
                    .parse()
                    .map_err(|_| format!("net profile: '{v}' is not a number (in '{part}')"))?;
                if !val.is_finite() || val < 0.0 {
                    return Err(format!("net profile: '{part}' must be a non-negative number"));
                }
                match k.trim().to_ascii_lowercase().as_str() {
                    "lag" | "latency" | "delay" => profile.one_way_latency_ms = val.min(5_000.0),
                    "jitter" => profile.jitter_ms = val.min(5_000.0),
                    "loss" => profile.loss_rate = (val / 100.0).min(0.95),
                    "dup" | "duplicate" => profile.duplicate_rate = (val / 100.0).min(1.0),
                    "reorder" => profile.reorder_rate = (val / 100.0).min(1.0),
                    "seed" => profile.seed = val as u64,
                    other => return Err(format!("net profile: unknown key '{other}'")),
                }
            } else if i == 0 {
                profile = match part.to_ascii_lowercase().as_str() {
                    "lan" => Self::lan(1),
                    "wan" => Self::wan_150ms_5pct(1),
                    "mobile" => Self::mobile(1),
                    "harsh" => Self::harsh(1),
                    other => {
                        return Err(format!(
                            "net profile: unknown preset '{other}' (use off, lan, wan, mobile, harsh or key=value list)"
                        ))
                    }
                };
            } else {
                return Err(format!("net profile: '{part}' is not key=value"));
            }
        }
        Ok(Some(profile))
    }

    /// Human-readable one-liner (status bars, logs).
    pub fn describe(&self) -> String {
        format!(
            "lag {:.0} ms, jitter {:.0} ms, loss {:.1}%, dup {:.1}%, reorder {:.1}%",
            self.one_way_latency_ms,
            self.jitter_ms,
            self.loss_rate * 100.0,
            self.duplicate_rate * 100.0,
            self.reorder_rate * 100.0
        )
    }

    /// 150 ms RTT (75 ms each way), +/- 10 ms jitter, 5% packet loss, 2% reorder, 0.5% duplicate.
    pub const fn wan_150ms_5pct(seed: u64) -> Self {
        Self {
            one_way_latency_ms: 75.0,
            jitter_ms: 10.0,
            loss_rate: 0.05,
            duplicate_rate: 0.005,
            reorder_rate: 0.02,
            seed,
        }
    }
}

/// Snapshot of exact wire-level traffic counters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BandwidthStats {
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub packets_tx: u64,
    pub packets_rx: u64,
    pub packets_dropped_sim: u64,
    pub packets_duplicated_sim: u64,
    pub elapsed_s: f64,
}

impl BandwidthStats {
    pub fn tx_bytes_per_sec(&self) -> f64 {
        if self.elapsed_s <= 1e-6 {
            0.0
        } else {
            self.bytes_tx as f64 / self.elapsed_s
        }
    }

    pub fn rx_bytes_per_sec(&self) -> f64 {
        if self.elapsed_s <= 1e-6 {
            0.0
        } else {
            self.bytes_rx as f64 / self.elapsed_s
        }
    }
}

/// Running wire-level traffic meter.
#[derive(Clone, Debug)]
pub struct BandwidthMeter {
    started_at: Instant,
    bytes_tx: u64,
    bytes_rx: u64,
    packets_tx: u64,
    packets_rx: u64,
    packets_dropped_sim: u64,
    packets_duplicated_sim: u64,
}

impl Default for BandwidthMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl BandwidthMeter {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            bytes_tx: 0,
            bytes_rx: 0,
            packets_tx: 0,
            packets_rx: 0,
            packets_dropped_sim: 0,
            packets_duplicated_sim: 0,
        }
    }

    pub fn record_tx(&mut self, bytes: usize) {
        self.bytes_tx = self.bytes_tx.saturating_add(bytes as u64);
        self.packets_tx = self.packets_tx.saturating_add(1);
    }

    pub fn record_rx(&mut self, bytes: usize) {
        self.bytes_rx = self.bytes_rx.saturating_add(bytes as u64);
        self.packets_rx = self.packets_rx.saturating_add(1);
    }

    pub fn record_sim_drop(&mut self) {
        self.packets_dropped_sim = self.packets_dropped_sim.saturating_add(1);
    }

    pub fn record_sim_dup(&mut self) {
        self.packets_duplicated_sim = self.packets_duplicated_sim.saturating_add(1);
    }

    pub fn snapshot(&self) -> BandwidthStats {
        BandwidthStats {
            bytes_tx: self.bytes_tx,
            bytes_rx: self.bytes_rx,
            packets_tx: self.packets_tx,
            packets_rx: self.packets_rx,
            packets_dropped_sim: self.packets_dropped_sim,
            packets_duplicated_sim: self.packets_duplicated_sim,
            elapsed_s: self.started_at.elapsed().as_secs_f64(),
        }
    }
}

/// Datagram socket abstraction allowing ETAS v12 to run identically over real UDP
/// or the simulated network-conditions wrapper.
pub trait PacketSocket {
    fn local_addr(&self) -> Result<SocketAddr, std::io::Error>;
    fn send_to(&mut self, buf: &[u8], to: SocketAddr) -> Result<usize, std::io::Error>;
    fn recv_from(&mut self, buf: &mut [u8]) -> Result<(usize, SocketAddr), std::io::Error>;
    fn pump(&mut self);
    fn bandwidth_snapshot(&self) -> BandwidthStats;
}

/// Real non-blocking OS UDP socket with wire bandwidth metering.
#[derive(Debug)]
pub struct RealUdpSocket {
    socket: UdpSocket,
    meter: BandwidthMeter,
}

impl RealUdpSocket {
    pub fn bind(addr: SocketAddr) -> Result<Self, std::io::Error> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            meter: BandwidthMeter::new(),
        })
    }
}

impl PacketSocket for RealUdpSocket {
    fn local_addr(&self) -> Result<SocketAddr, std::io::Error> {
        self.socket.local_addr()
    }

    fn send_to(&mut self, buf: &[u8], to: SocketAddr) -> Result<usize, std::io::Error> {
        let n = self.socket.send_to(buf, to)?;
        self.meter.record_tx(n);
        Ok(n)
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> Result<(usize, SocketAddr), std::io::Error> {
        let (n, src) = self.socket.recv_from(buf)?;
        self.meter.record_rx(n);
        Ok((n, src))
    }

    fn pump(&mut self) {}

    fn bandwidth_snapshot(&self) -> BandwidthStats {
        self.meter.snapshot()
    }
}


/// Deterministic xorshift64* PRNG for reproducible impairment simulation.
#[derive(Clone, Copy, Debug)]
struct SimRng {
    state: u64,
}

impl SimRng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9e37_79b9_7f4a_7c15
            } else {
                seed
            },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

#[derive(Eq, PartialEq)]
struct DelayedPacket {
    deliver_at: Instant,
    seq: u64,
    to: SocketAddr,
    data: Vec<u8>,
}

impl Ord for DelayedPacket {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.deliver_at
            .cmp(&other.deliver_at)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

impl PartialOrd for DelayedPacket {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Real OS UDP socket wrapped with deterministic latency, jitter, packet loss, reordering, and
/// duplication on outbound datagrams.
pub struct SimulatedUdpSocket {
    socket: UdpSocket,
    profile: NetConditionProfile,
    rng: SimRng,
    queue: BinaryHeap<Reverse<DelayedPacket>>,
    next_seq: u64,
    meter: BandwidthMeter,
    /// Reference instant and manually advanced offset; `None` follows the wall clock.
    virtual_clock: Option<(Instant, Duration)>,
}

impl std::fmt::Debug for SimulatedUdpSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulatedUdpSocket")
            .field("local_addr", &self.socket.local_addr().ok())
            .field("profile", &self.profile)
            .field("queued_packets", &self.queue.len())
            .finish()
    }
}

impl SimulatedUdpSocket {
    pub fn bind(addr: SocketAddr, profile: NetConditionProfile) -> Result<Self, std::io::Error> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            profile,
            rng: SimRng::new(profile.seed),
            queue: BinaryHeap::new(),
            next_seq: 1,
            meter: BandwidthMeter::new(),
            virtual_clock: None,
        })
    }

    /// Replace the wall clock with a manually advanced one so delivery times are exact and tests
    /// never depend on how fast the machine runs.
    pub fn use_virtual_clock(&mut self) {
        self.virtual_clock = Some((Instant::now(), Duration::ZERO));
    }

    pub fn advance_virtual_clock(&mut self, by: Duration) {
        if let Some((_, off)) = self.virtual_clock.as_mut() {
            *off += by;
        }
        self.flush_ready();
    }

    fn now(&self) -> Instant {
        match self.virtual_clock {
            Some((base, off)) => base + off,
            None => Instant::now(),
        }
    }

    pub fn profile(&self) -> NetConditionProfile {
        self.profile
    }

    pub fn set_profile(&mut self, profile: NetConditionProfile) {
        self.profile = profile;
    }

    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    fn compute_delay(&mut self) -> Duration {
        let base = self.profile.one_way_latency_ms.max(0.0);
        let jitter = if self.profile.jitter_ms > 0.0 {
            (self.rng.next_f32() * 2.0 - 1.0) * self.profile.jitter_ms
        } else {
            0.0
        };
        let reorder_extra = if self.profile.reorder_rate > 0.0
            && self.rng.next_f32() < self.profile.reorder_rate
        {
            15.0 + self.rng.next_f32() * 30.0
        } else {
            0.0
        };
        let total_ms = (base + jitter + reorder_extra).max(0.0);
        Duration::from_secs_f32(total_ms / 1000.0)
    }

    fn flush_ready(&mut self) {
        let now = self.now();
        while let Some(Reverse(front)) = self.queue.peek() {
            if front.deliver_at > now {
                break;
            }
            if let Some(Reverse(pkt)) = self.queue.pop() {
                if let Ok(n) = self.socket.send_to(&pkt.data, pkt.to) {
                    self.meter.record_tx(n);
                }
            }
        }
    }
}

impl PacketSocket for SimulatedUdpSocket {
    fn local_addr(&self) -> Result<SocketAddr, std::io::Error> {
        self.socket.local_addr()
    }

    fn send_to(&mut self, buf: &[u8], to: SocketAddr) -> Result<usize, std::io::Error> {
        self.flush_ready();
        if self.profile.loss_rate > 0.0 && self.rng.next_f32() < self.profile.loss_rate {
            self.meter.record_sim_drop();
            return Ok(buf.len());
        }

        let delay = self.compute_delay();
        if delay.is_zero() && self.queue.is_empty() {
            let n = self.socket.send_to(buf, to)?;
            self.meter.record_tx(n);
        } else {
            let seq = self.next_seq;
            self.next_seq = self.next_seq.wrapping_add(1);
            self.queue.push(Reverse(DelayedPacket {
                deliver_at: self.now() + delay,
                seq,
                to,
                data: buf.to_vec(),
            }));
        }

        if self.profile.duplicate_rate > 0.0 && self.rng.next_f32() < self.profile.duplicate_rate {
            self.meter.record_sim_dup();
            let dup_delay = delay + Duration::from_millis(4);
            let seq = self.next_seq;
            self.next_seq = self.next_seq.wrapping_add(1);
            self.queue.push(Reverse(DelayedPacket {
                deliver_at: self.now() + dup_delay,
                seq,
                to,
                data: buf.to_vec(),
            }));
        }

        Ok(buf.len())
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> Result<(usize, SocketAddr), std::io::Error> {
        self.flush_ready();
        match self.socket.recv_from(buf) {
            Ok((n, src)) => {
                self.meter.record_rx(n);
                Ok((n, src))
            }
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {
                Err(std::io::Error::new(ErrorKind::WouldBlock, "icmp reset ignored"))
            }
            Err(e) => Err(e),
        }
    }

    fn pump(&mut self) {
        self.flush_ready();
    }

    fn bandwidth_snapshot(&self) -> BandwidthStats {
        self.meter.snapshot()
    }
}

// ============================================================================
// Pluggable EtasTransport Implementations (UDP, SimulatedUDP, InMemory)
// ============================================================================

const DEFAULT_TRANSPORT_MTU: usize = 1200;

/// Maximum number of verified remote UDP peers tracked concurrently.
pub const MAX_TRACKED_PEERS: usize = 256;
/// Maximum number of unverified (pre-auth) remote UDP addresses tracked in the FIFO eviction ring.
/// Keeping unverified addresses in a small oldest-evicting ring prevents junk-packet floods from
/// locking out legitimate new joins or evicting verified peers.
pub const MAX_UNVERIFIED_PEERS: usize = 64;
/// Idle timeout after which an inactive verified UDP peer entry may be evicted when full.
pub const IDLE_PEER_TIMEOUT: Duration = Duration::from_secs(60);

/// Real non-blocking UDP implementation of [`EtasTransport`] mapping `SocketAddr <-> PeerId`.
#[derive(Debug)]
pub struct UdpTransport {
    socket: UdpSocketKind,
    local_id: PeerId,
    next_peer_id: u64,
    addr_to_peer: HashMap<SocketAddr, PeerId>,
    peer_to_addr: HashMap<PeerId, SocketAddr>,
    peer_last_seen: HashMap<PeerId, Instant>,
    verified_peers: HashSet<PeerId>,
    unverified_order: VecDeque<PeerId>,
    pending_events: VecDeque<EtasTransportEvent>,
    recv_buf: Vec<u8>,
}

/// Socket behind a [`UdpTransport`]: the OS socket, optionally wrapped in the network emulator.
#[derive(Debug)]
pub enum UdpSocketKind {
    Real(RealUdpSocket),
    Emulated(Box<SimulatedUdpSocket>),
}

impl PacketSocket for UdpSocketKind {
    fn local_addr(&self) -> Result<SocketAddr, std::io::Error> {
        match self {
            Self::Real(s) => s.local_addr(),
            Self::Emulated(s) => s.local_addr(),
        }
    }
    fn send_to(&mut self, buf: &[u8], to: SocketAddr) -> Result<usize, std::io::Error> {
        match self {
            Self::Real(s) => s.send_to(buf, to),
            Self::Emulated(s) => s.send_to(buf, to),
        }
    }
    fn recv_from(&mut self, buf: &mut [u8]) -> Result<(usize, SocketAddr), std::io::Error> {
        match self {
            Self::Real(s) => s.recv_from(buf),
            Self::Emulated(s) => s.recv_from(buf),
        }
    }
    fn pump(&mut self) {
        match self {
            Self::Real(s) => s.pump(),
            Self::Emulated(s) => s.pump(),
        }
    }
    fn bandwidth_snapshot(&self) -> BandwidthStats {
        match self {
            Self::Real(s) => s.bandwidth_snapshot(),
            Self::Emulated(s) => s.bandwidth_snapshot(),
        }
    }
}

static DEFAULT_NET_PROFILE: std::sync::Mutex<Option<NetConditionProfile>> =
    std::sync::Mutex::new(None);

/// Process-wide emulation profile applied by `UdpTransport::bind`. The player sets it from
/// `--net-profile` before any session starts so every transport the runtime opens is emulated.
pub fn set_default_net_profile(profile: Option<NetConditionProfile>) {
    *DEFAULT_NET_PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = profile;
}

pub fn default_net_profile() -> Option<NetConditionProfile> {
    *DEFAULT_NET_PROFILE.lock().unwrap_or_else(|e| e.into_inner())
}

impl UdpTransport {
    pub fn bind(addr: SocketAddr) -> Result<Self, std::io::Error> {
        Self::bind_with_profile(addr, default_net_profile())
    }

    /// Bind a transport whose outgoing datagrams pass through the network emulator when
    /// `profile` is set (lag, jitter, loss, duplication, reordering). The player's
    /// `--net-profile` flag and the editor's multiplayer PIE both come through here, so the
    /// shipped runtime is exercised exactly as it would be on a bad link.
    pub fn bind_with_profile(
        addr: SocketAddr,
        profile: Option<NetConditionProfile>,
    ) -> Result<Self, std::io::Error> {
        let socket = match profile {
            Some(p) => UdpSocketKind::Emulated(Box::new(SimulatedUdpSocket::bind(addr, p)?)),
            None => UdpSocketKind::Real(RealUdpSocket::bind(addr)?),
        };
        Ok(Self {
            socket,
            local_id: PeerId(0),
            next_peer_id: 1,
            addr_to_peer: HashMap::new(),
            peer_to_addr: HashMap::new(),
            peer_last_seen: HashMap::new(),
            verified_peers: HashSet::new(),
            unverified_order: VecDeque::with_capacity(MAX_UNVERIFIED_PEERS),
            pending_events: VecDeque::new(),
            recv_buf: vec![0u8; 4096],
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, std::io::Error> {
        self.socket.local_addr()
    }

    /// The emulation profile in effect, if any.
    pub fn net_profile(&self) -> Option<NetConditionProfile> {
        match &self.socket {
            UdpSocketKind::Real(_) => None,
            UdpSocketKind::Emulated(s) => Some(s.profile()),
        }
    }

    /// Change the emulation profile on a transport created with one. Returns false when this
    /// transport was bound without emulation.
    pub fn set_net_profile(&mut self, profile: NetConditionProfile) -> bool {
        match &mut self.socket {
            UdpSocketKind::Real(_) => false,
            UdpSocketKind::Emulated(s) => {
                s.set_profile(profile);
                true
            }
        }
    }

    /// Number of currently tracked remote UDP peers (verified + unverified).
    pub fn tracked_peer_count(&self) -> usize {
        self.addr_to_peer.len()
    }

    /// Number of verified remote UDP peers.
    pub fn verified_peer_count(&self) -> usize {
        self.verified_peers.len()
    }

    fn evict_idle_verified_peers(&mut self, now: Instant) {
        let stale: Vec<PeerId> = self
            .verified_peers
            .iter()
            .copied()
            .filter(|pid| {
                self.peer_last_seen
                    .get(pid)
                    .is_some_and(|&seen| now.duration_since(seen) >= IDLE_PEER_TIMEOUT)
            })
            .collect();
        for pid in stale {
            self.disconnect_peer(pid);
        }
    }

    fn evict_oldest_unverified(&mut self) {
        while let Some(old_pid) = self.unverified_order.pop_front() {
            if !self.verified_peers.contains(&old_pid) && self.peer_to_addr.contains_key(&old_pid) {
                self.peer_last_seen.remove(&old_pid);
                if let Some(addr) = self.peer_to_addr.remove(&old_pid) {
                    self.addr_to_peer.remove(&addr);
                }
                break;
            }
        }
    }

    /// Register an incoming remote `SocketAddr` into the evictable unverified ring (never evicting
    /// verified peers and never locking out new arrivals).
    pub fn try_register_peer(&mut self, addr: SocketAddr) -> Option<PeerId> {
        let now = Instant::now();
        if let Some(&id) = self.addr_to_peer.get(&addr) {
            self.peer_last_seen.insert(id, now);
            return Some(id);
        }
        let unverified_count = self.addr_to_peer.len().saturating_sub(self.verified_peers.len());
        if unverified_count >= MAX_UNVERIFIED_PEERS {
            self.evict_oldest_unverified();
        }
        let id = PeerId(self.next_peer_id);
        self.next_peer_id = self.next_peer_id.wrapping_add(1).max(1);
        self.addr_to_peer.insert(addr, id);
        self.peer_to_addr.insert(id, addr);
        self.peer_last_seen.insert(id, now);
        self.unverified_order.push_back(id);
        Some(id)
    }

    /// Register a known outbound `SocketAddr` and immediately mark it verified.
    pub fn register_peer(&mut self, addr: SocketAddr) -> PeerId {
        let id = self
            .try_register_peer(addr)
            .expect("unverified ring always makes room");
        self.mark_peer_verified(id);
        id
    }

    pub fn peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        self.peer_to_addr.get(&peer).copied()
    }
}

impl EtasTransport for UdpTransport {
    fn local_peer_id(&self) -> PeerId {
        self.local_id
    }

    fn mtu(&self) -> usize {
        DEFAULT_TRANSPORT_MTU
    }

    fn send_datagram(
        &mut self,
        to: PeerId,
        _channel: TransportChannelHint,
        payload: &[u8],
    ) -> Result<usize, std::io::Error> {
        let Some(&addr) = self.peer_to_addr.get(&to) else {
            return Err(std::io::Error::new(
                ErrorKind::NotConnected,
                "unknown UDP PeerId",
            ));
        };
        self.socket.send_to(payload, addr)
    }

    fn poll_events(&mut self) -> Vec<EtasTransportEvent> {
        let mut events: Vec<EtasTransportEvent> = self.pending_events.drain(..).collect();
        self.socket.pump();
        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, src)) => {
                    let is_new = !self.addr_to_peer.contains_key(&src);
                    let Some(pid) = self.try_register_peer(src) else {
                        continue;
                    };
                    if is_new {
                        events.push(EtasTransportEvent::PeerConnected(pid));
                    }
                    events.push(EtasTransportEvent::Datagram {
                        from: pid,
                        payload: self.recv_buf[..len].to_vec(),
                    });
                }
                Err(ref e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(_) => break,
            }
        }
        events
    }

    fn disconnect_peer(&mut self, peer: PeerId) {
        if !self.verified_peers.remove(&peer) {
            self.unverified_order.retain(|&id| id != peer);
        }
        self.peer_last_seen.remove(&peer);
        if let Some(addr) = self.peer_to_addr.remove(&peer) {
            self.addr_to_peer.remove(&addr);
        }
    }

    fn mark_peer_verified(&mut self, peer: PeerId) {
        if !self.peer_to_addr.contains_key(&peer) {
            return;
        }
        if self.verified_peers.len() >= MAX_TRACKED_PEERS {
            self.evict_idle_verified_peers(Instant::now());
        }
        if self.verified_peers.len() < MAX_TRACKED_PEERS && self.verified_peers.insert(peer) {
            self.unverified_order.retain(|&id| id != peer);
        }
    }

    fn peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        self.peer_to_addr.get(&peer).copied()
    }

    fn bandwidth_snapshot(&self) -> BandwidthStats {
        self.socket.bandwidth_snapshot()
    }
}

/// Real UDP implementation of [`EtasTransport`] wrapped with deterministic network impairments
/// (latency, jitter, loss, reordering, duplication).
#[derive(Debug)]
pub struct SimulatedUdpTransport {
    socket: SimulatedUdpSocket,
    local_id: PeerId,
    next_peer_id: u64,
    addr_to_peer: HashMap<SocketAddr, PeerId>,
    peer_to_addr: HashMap<PeerId, SocketAddr>,
    peer_last_seen: HashMap<PeerId, Instant>,
    verified_peers: HashSet<PeerId>,
    unverified_order: VecDeque<PeerId>,
    recv_buf: Vec<u8>,
}

impl SimulatedUdpTransport {
    pub fn bind(addr: SocketAddr, profile: NetConditionProfile) -> Result<Self, std::io::Error> {
        let socket = SimulatedUdpSocket::bind(addr, profile)?;
        Ok(Self {
            socket,
            local_id: PeerId(0),
            next_peer_id: 1,
            addr_to_peer: HashMap::new(),
            peer_to_addr: HashMap::new(),
            peer_last_seen: HashMap::new(),
            verified_peers: HashSet::new(),
            unverified_order: VecDeque::with_capacity(MAX_UNVERIFIED_PEERS),
            recv_buf: vec![0u8; 4096],
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, std::io::Error> {
        self.socket.local_addr()
    }

    fn evict_idle_verified_peers(&mut self, now: Instant) {
        let stale: Vec<PeerId> = self
            .verified_peers
            .iter()
            .copied()
            .filter(|pid| {
                self.peer_last_seen
                    .get(pid)
                    .is_some_and(|&seen| now.duration_since(seen) >= IDLE_PEER_TIMEOUT)
            })
            .collect();
        for pid in stale {
            self.disconnect_peer(pid);
        }
    }

    fn evict_oldest_unverified(&mut self) {
        while let Some(old_pid) = self.unverified_order.pop_front() {
            if !self.verified_peers.contains(&old_pid) && self.peer_to_addr.contains_key(&old_pid) {
                self.peer_last_seen.remove(&old_pid);
                if let Some(addr) = self.peer_to_addr.remove(&old_pid) {
                    self.addr_to_peer.remove(&addr);
                }
                break;
            }
        }
    }

    pub fn try_register_peer(&mut self, addr: SocketAddr) -> Option<PeerId> {
        let now = Instant::now();
        if let Some(&id) = self.addr_to_peer.get(&addr) {
            self.peer_last_seen.insert(id, now);
            return Some(id);
        }
        let unverified_count = self.addr_to_peer.len().saturating_sub(self.verified_peers.len());
        if unverified_count >= MAX_UNVERIFIED_PEERS {
            self.evict_oldest_unverified();
        }
        let id = PeerId(self.next_peer_id);
        self.next_peer_id = self.next_peer_id.wrapping_add(1).max(1);
        self.addr_to_peer.insert(addr, id);
        self.peer_to_addr.insert(id, addr);
        self.peer_last_seen.insert(id, now);
        self.unverified_order.push_back(id);
        Some(id)
    }

    pub fn register_peer(&mut self, addr: SocketAddr) -> PeerId {
        let id = self
            .try_register_peer(addr)
            .expect("unverified ring always makes room");
        self.mark_peer_verified(id);
        id
    }
}

impl EtasTransport for SimulatedUdpTransport {
    fn local_peer_id(&self) -> PeerId {
        self.local_id
    }

    fn mtu(&self) -> usize {
        DEFAULT_TRANSPORT_MTU
    }

    fn send_datagram(
        &mut self,
        to: PeerId,
        _channel: TransportChannelHint,
        payload: &[u8],
    ) -> Result<usize, std::io::Error> {
        let Some(&addr) = self.peer_to_addr.get(&to) else {
            return Err(std::io::Error::new(
                ErrorKind::NotConnected,
                "unknown SimulatedUdp PeerId",
            ));
        };
        self.socket.send_to(payload, addr)
    }

    fn poll_events(&mut self) -> Vec<EtasTransportEvent> {
        let mut events = Vec::new();
        self.socket.pump();
        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, src)) => {
                    let is_new = !self.addr_to_peer.contains_key(&src);
                    let Some(pid) = self.try_register_peer(src) else {
                        continue;
                    };
                    if is_new {
                        events.push(EtasTransportEvent::PeerConnected(pid));
                    }
                    events.push(EtasTransportEvent::Datagram {
                        from: pid,
                        payload: self.recv_buf[..len].to_vec(),
                    });
                }
                Err(ref e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(_) => break,
            }
        }
        events
    }

    fn disconnect_peer(&mut self, peer: PeerId) {
        if !self.verified_peers.remove(&peer) {
            self.unverified_order.retain(|&id| id != peer);
        }
        self.peer_last_seen.remove(&peer);
        if let Some(addr) = self.peer_to_addr.remove(&peer) {
            self.addr_to_peer.remove(&addr);
        }
    }

    fn mark_peer_verified(&mut self, peer: PeerId) {
        if !self.peer_to_addr.contains_key(&peer) {
            return;
        }
        if self.verified_peers.len() >= MAX_TRACKED_PEERS {
            self.evict_idle_verified_peers(Instant::now());
        }
        if self.verified_peers.len() < MAX_TRACKED_PEERS && self.verified_peers.insert(peer) {
            self.unverified_order.retain(|&id| id != peer);
        }
    }

    fn peer_addr(&self, peer: PeerId) -> Option<SocketAddr> {
        self.peer_to_addr.get(&peer).copied()
    }

    fn bandwidth_snapshot(&self) -> BandwidthStats {
        self.socket.bandwidth_snapshot()
    }
}

#[derive(Default)]
struct InMemoryHub {
    next_id: u64,
    inboxes: HashMap<PeerId, VecDeque<EtasTransportEvent>>,
}

/// Zero-socket in-memory router creating [`InMemoryTransport`] endpoints for deterministic tests
/// and proving ETAS v12 is completely transport-agnostic.
#[derive(Clone, Default)]
pub struct InMemoryNetwork {
    hub: Arc<Mutex<InMemoryHub>>,
}

impl InMemoryNetwork {
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate a new [`InMemoryTransport`] endpoint with the default MTU.
    pub fn add_endpoint(&self) -> InMemoryTransport {
        self.add_endpoint_with_mtu(DEFAULT_TRANSPORT_MTU)
    }

    /// Allocate a new [`InMemoryTransport`] endpoint with a custom MTU (e.g. `1170` for EOS P2P).
    pub fn add_endpoint_with_mtu(&self, mtu: usize) -> InMemoryTransport {
        let mut guard = self.hub.lock().unwrap();
        guard.next_id += 1;
        let id = PeerId(guard.next_id);
        guard.inboxes.insert(id, VecDeque::new());
        InMemoryTransport {
            local_id: id,
            mtu: mtu.max(512),
            hub: self.hub.clone(),
            meter: BandwidthMeter::new(),
        }
    }
}

/// Pure in-memory implementation of [`EtasTransport`] (zero OS sockets).
pub struct InMemoryTransport {
    local_id: PeerId,
    mtu: usize,
    hub: Arc<Mutex<InMemoryHub>>,
    meter: BandwidthMeter,
}

impl EtasTransport for InMemoryTransport {
    fn local_peer_id(&self) -> PeerId {
        self.local_id
    }

    fn mtu(&self) -> usize {
        self.mtu
    }

    fn open_peer(&mut self, peer: PeerId) -> Result<(), std::io::Error> {
        let mut guard = self.hub.lock().unwrap();
        let Some(inbox) = guard.inboxes.get_mut(&peer) else {
            return Err(std::io::Error::new(
                ErrorKind::NotConnected,
                "in-memory peer does not exist",
            ));
        };
        inbox.push_back(EtasTransportEvent::PeerConnected(self.local_id));
        Ok(())
    }

    fn send_datagram(
        &mut self,
        to: PeerId,
        _channel: TransportChannelHint,
        payload: &[u8],
    ) -> Result<usize, std::io::Error> {
        let mut guard = self.hub.lock().unwrap();
        let Some(inbox) = guard.inboxes.get_mut(&to) else {
            return Err(std::io::Error::new(
                ErrorKind::NotConnected,
                "in-memory peer does not exist",
            ));
        };
        inbox.push_back(EtasTransportEvent::Datagram {
            from: self.local_id,
            payload: payload.to_vec(),
        });
        self.meter.record_tx(payload.len());
        Ok(payload.len())
    }

    fn poll_events(&mut self) -> Vec<EtasTransportEvent> {
        let mut guard = self.hub.lock().unwrap();
        let events: Vec<EtasTransportEvent> = guard
            .inboxes
            .get_mut(&self.local_id)
            .map(|q| q.drain(..).collect())
            .unwrap_or_default();
        for ev in &events {
            if let EtasTransportEvent::Datagram { payload, .. } = ev {
                self.meter.record_rx(payload.len());
            }
        }
        events
    }

    fn disconnect_peer(&mut self, peer: PeerId) {
        let mut guard = self.hub.lock().unwrap();
        if let Some(inbox) = guard.inboxes.get_mut(&peer) {
            inbox.push_back(EtasTransportEvent::PeerDisconnected {
                peer: self.local_id,
                reason: "disconnected".to_string(),
            });
        }
    }

    fn bandwidth_snapshot(&self) -> BandwidthStats {
        self.meter.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn loopback_ephemeral() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
    }

    #[test]
    fn verified_udp_peers_leave_the_unverified_queue() {
        let mut real = UdpTransport::bind(loopback_ephemeral()).unwrap();
        let mut simulated =
            SimulatedUdpTransport::bind(loopback_ephemeral(), NetConditionProfile::perfect())
                .unwrap();
        for port in 10_000..10_000 + MAX_UNVERIFIED_PEERS as u16 * 2 {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            real.register_peer(address);
            simulated.register_peer(address);
        }
        assert!(real.unverified_order.is_empty());
        assert!(simulated.unverified_order.is_empty());
    }

    #[test]
    fn simulated_udp_enforces_latency_and_bandwidth_metering() {
        let profile = NetConditionProfile {
            one_way_latency_ms: 55.0,
            jitter_ms: 0.0,
            loss_rate: 0.0,
            duplicate_rate: 0.0,
            reorder_rate: 0.0,
            seed: 42,
        };
        let mut sender = SimulatedUdpSocket::bind(loopback_ephemeral(), profile).unwrap();
        let mut receiver = RealUdpSocket::bind(loopback_ephemeral()).unwrap();
        let dst = receiver.local_addr().unwrap();

        let t0 = Instant::now();
        sender.send_to(b"hello-sim", dst).unwrap();

        let mut buf = [0u8; 64];
        // Immediately after send, packet must not have arrived yet.
        sender.pump();
        assert!(receiver.recv_from(&mut buf).is_err());

        let mut received = None;
        while t0.elapsed() < Duration::from_millis(400) {
            sender.pump();
            if let Ok((n, _)) = receiver.recv_from(&mut buf) {
                received = Some((buf[..n].to_vec(), t0.elapsed()));
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        let (payload, elapsed) = received.expect("packet must arrive after simulated delay");
        assert_eq!(payload, b"hello-sim");
        assert!(
            elapsed >= Duration::from_millis(45),
            "expected >=45ms delay, got {:?}",
            elapsed
        );
        assert_eq!(sender.bandwidth_snapshot().bytes_tx, 9);
        assert_eq!(receiver.bandwidth_snapshot().bytes_rx, 9);
    }

    #[test]
    fn simulated_udp_drops_packets_at_configured_rate() {
        let profile = NetConditionProfile {
            one_way_latency_ms: 0.0,
            jitter_ms: 0.0,
            loss_rate: 0.50,
            duplicate_rate: 0.0,
            reorder_rate: 0.0,
            seed: 99,
        };
        let mut sender = SimulatedUdpSocket::bind(loopback_ephemeral(), profile).unwrap();
        let mut receiver = RealUdpSocket::bind(loopback_ephemeral()).unwrap();
        let dst = receiver.local_addr().unwrap();

        for i in 0..200u32 {
            sender.send_to(&i.to_le_bytes(), dst).unwrap();
        }
        sender.pump();
        std::thread::sleep(Duration::from_millis(10));

        let mut got = 0usize;
        let mut buf = [0u8; 32];
        while receiver.recv_from(&mut buf).is_ok() {
            got += 1;
        }
        let drops = sender.bandwidth_snapshot().packets_dropped_sim;
        assert!(
            (65..=135).contains(&got),
            "expected ~100/200 packets delivered at 50% loss, got {got} (drops={drops})"
        );
        assert!((65..=135).contains(&drops));
    }

    #[test]
    fn in_memory_and_udp_transports_deliver_datagrams_by_peer_id() {
        let net = InMemoryNetwork::new();
        let mut a = net.add_endpoint();
        let mut b = net.add_endpoint();
        let b_id = b.local_peer_id();
        a.send_datagram(b_id, TransportChannelHint::Reliable, b"etas-in-mem")
            .unwrap();
        let evs = b.poll_events();
        assert_eq!(evs.len(), 1);
        assert_eq!(
            evs[0],
            EtasTransportEvent::Datagram {
                from: a.local_peer_id(),
                payload: b"etas-in-mem".to_vec(),
            }
        );

        let mut ua = UdpTransport::bind(loopback_ephemeral()).unwrap();
        let mut ub = UdpTransport::bind(loopback_ephemeral()).unwrap();
        let ub_pid = ua.register_peer(ub.local_addr().unwrap());
        ua.send_datagram(ub_pid, TransportChannelHint::Unreliable, b"etas-udp")
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let uevs = ub.poll_events();
        assert!(uevs.iter().any(|e| matches!(
            e,
            EtasTransportEvent::Datagram { payload, .. } if payload == b"etas-udp"
        )));
    }

    #[test]
    fn udp_transport_caps_tracked_peers_and_in_memory_supports_open_peer_and_custom_mtu() {
        let mut ut = UdpTransport::bind(loopback_ephemeral()).unwrap();
        let legit_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9_999);
        let legit_pid = ut.register_peer(legit_addr);
        assert_eq!(ut.verified_peer_count(), 1);

        // Flood 400 unverified addresses: unverified ring evicts oldest FIFO, never evicts verified
        // peers, and never locks out subsequent legitimate arrivals.
        for port in 10_000..10_400u16 {
            let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
            assert!(ut.try_register_peer(addr).is_some());
        }
        assert_eq!(ut.verified_peer_count(), 1);
        assert_eq!(ut.peer_addr(legit_pid), Some(legit_addr));
        assert!(ut.tracked_peer_count() <= 1 + MAX_UNVERIFIED_PEERS);

        let net = InMemoryNetwork::new();
        let mut a = net.add_endpoint_with_mtu(1170);
        let mut b = net.add_endpoint_with_mtu(1170);
        assert_eq!(a.mtu(), 1170);
        a.open_peer(b.local_peer_id()).unwrap();
        let evs = b.poll_events();
        assert_eq!(evs, vec![EtasTransportEvent::PeerConnected(a.local_peer_id())]);
    }
    #[test]
    fn net_profile_specs_parse_presets_and_overrides() {
        assert_eq!(NetConditionProfile::parse("off").unwrap(), None);
        assert_eq!(NetConditionProfile::parse("").unwrap(), None);
        let wan = NetConditionProfile::parse("wan").unwrap().unwrap();
        assert!((wan.one_way_latency_ms - 75.0).abs() < 1e-3 && (wan.loss_rate - 0.05).abs() < 1e-6);
        let custom = NetConditionProfile::parse("lag=80,jitter=15,loss=3,dup=0.5,reorder=2,seed=9")
            .unwrap()
            .unwrap();
        assert_eq!(custom.one_way_latency_ms, 80.0);
        assert_eq!(custom.jitter_ms, 15.0);
        assert!((custom.loss_rate - 0.03).abs() < 1e-6);
        assert!((custom.duplicate_rate - 0.005).abs() < 1e-6);
        assert!((custom.reorder_rate - 0.02).abs() < 1e-6);
        assert_eq!(custom.seed, 9);
        let tweaked = NetConditionProfile::parse("harsh,loss=25").unwrap().unwrap();
        assert!((tweaked.loss_rate - 0.25).abs() < 1e-6);
        assert_eq!(tweaked.one_way_latency_ms, 120.0);
        assert!(NetConditionProfile::parse("warp").is_err());
        assert!(NetConditionProfile::parse("lag=-3").is_err());
        assert!(NetConditionProfile::parse("lag=x").is_err());
        assert!(NetConditionProfile::parse("wan,bogus=1").is_err());
        assert!(!custom.describe().is_empty());
    }

    #[test]
    fn virtual_clock_delivers_exactly_at_the_configured_delay() {
        let profile = NetConditionProfile::parse("lag=50,seed=3").unwrap().unwrap();
        let mut sender = SimulatedUdpSocket::bind(loopback_ephemeral(), profile).unwrap();
        sender.use_virtual_clock();
        let mut receiver = RealUdpSocket::bind(loopback_ephemeral()).unwrap();
        let dst = receiver.local_addr().unwrap();
        sender.send_to(b"tick", dst).unwrap();
        assert_eq!(sender.queued_len(), 1);
        sender.advance_virtual_clock(Duration::from_millis(49));
        assert_eq!(sender.queued_len(), 1, "must still be in flight at 49 ms");
        sender.advance_virtual_clock(Duration::from_millis(2));
        assert_eq!(sender.queued_len(), 0, "released once the 50 ms delay has elapsed");
    }

    #[test]
    fn emulated_loss_is_reproducible_for_a_seed() {
        let run = |seed: u64| {
            let profile = NetConditionProfile {
                loss_rate: 0.3,
                seed,
                ..NetConditionProfile::perfect()
            };
            let mut s = SimulatedUdpSocket::bind(loopback_ephemeral(), profile).unwrap();
            let r = RealUdpSocket::bind(loopback_ephemeral()).unwrap();
            let dst = r.local_addr().unwrap();
            for _ in 0..1000 {
                s.send_to(&[1, 2, 3], dst).unwrap();
            }
            s.bandwidth_snapshot().packets_dropped_sim
        };
        let a = run(77);
        assert_eq!(a, run(77), "same seed, same drops");
        assert!((250..=350).contains(&a), "about 30% of 1000 dropped, got {a}");
    }

    #[test]
    fn udp_transport_bound_with_a_profile_reports_and_changes_it() {
        let p = NetConditionProfile::parse("lan").unwrap();
        let mut t = UdpTransport::bind_with_profile(loopback_ephemeral(), p).unwrap();
        assert_eq!(t.net_profile(), p);
        assert!(t.set_net_profile(NetConditionProfile::harsh(2)));
        assert_eq!(t.net_profile().unwrap().loss_rate, 0.15);
        let mut plain = UdpTransport::bind(loopback_ephemeral()).unwrap();
        assert!(plain.net_profile().is_none());
        assert!(!plain.set_net_profile(NetConditionProfile::lan(1)));
    }
}
