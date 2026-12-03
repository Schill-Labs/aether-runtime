//! Framed multiplexed UDP transport over non-blocking `std::net::UdpSocket` with
//! IEEE 802.3 CRC-32 integrity checks, MTU guard, independent channel sequencing (no
//! cross-channel head-of-line blocking), reliable ordered/unordered delivery, Karn-aware
//! SRTT/RTO retransmission, and graceful disconnect.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const WIRE_MAGIC: [u8; 4] = *b"AETH";
pub const WIRE_VERSION: u8 = 1;
pub const MAX_MTU_BYTES: usize = 1200;
pub const FRAME_HEADER_LEN: usize = 28;
pub const FRAME_TRAILER_LEN: usize = 4;
pub const MAX_PAYLOAD_BYTES: usize = MAX_MTU_BYTES - FRAME_HEADER_LEN - FRAME_TRAILER_LEN;
pub const MAX_REORDER_BUFFER: usize = 1024;
pub const MAX_IN_FLIGHT: usize = 512;
pub const MAX_RETRIES: u32 = 8;
pub const DEFAULT_PEER_TIMEOUT: Duration = Duration::from_secs(10);

const FLAG_ACK_ONLY: u16 = 0x0001;
const FLAG_DISCONNECT: u16 = 0x0002;
const FLAG_HEARTBEAT: u16 = 0x0004;

const MAX_SEEN_UNORDERED: usize = 2048;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Unreliable = 0,
    ReliableUnordered = 1,
    ReliableOrdered = 2,
    Control = 3,
}

impl Channel {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Unreliable),
            1 => Some(Self::ReliableUnordered),
            2 => Some(Self::ReliableOrdered),
            3 => Some(Self::Control),
            _ => None,
        }
    }

    fn is_reliable(self) -> bool {
        matches!(self, Self::ReliableUnordered | Self::ReliableOrdered)
    }
}

#[derive(Clone, Debug)]
pub struct NetTransportConfig {
    pub max_mtu: usize,
    pub max_retries: u32,
    pub peer_timeout: Duration,
    pub initial_rto_ms: f32,
}

impl Default for NetTransportConfig {
    fn default() -> Self {
        Self {
            max_mtu: MAX_MTU_BYTES,
            max_retries: MAX_RETRIES,
            peer_timeout: DEFAULT_PEER_TIMEOUT,
            initial_rto_ms: 120.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PeerStats {
    pub rtt_ms: f32,
    pub jitter_ms: f32,
    pub rto_ms: f32,
    pub packets_sent: u64,
    pub packets_acked: u64,
    pub retransmits: u64,
    pub packets_dropped_crc: u64,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedPacket {
    pub from: SocketAddr,
    pub channel: Channel,
    pub packet_seq: u32,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportEvent {
    Packet(ReceivedPacket),
    PeerDisconnected { addr: SocketAddr, graceful: bool },
}

#[derive(Debug)]
pub enum TransportError {
    Io(std::io::Error),
    PayloadTooLarge { size: usize, max: usize },
    InvalidFrame(&'static str),
    PeerDisconnected(SocketAddr),
    InFlightQueueFull(SocketAddr),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "transport I/O error: {e}"),
            Self::PayloadTooLarge { size, max } => {
                write!(f, "payload size {size} exceeds MTU limit {max}")
            }
            Self::InvalidFrame(msg) => write!(f, "invalid frame: {msg}"),
            Self::PeerDisconnected(addr) => write!(f, "peer disconnected: {addr}"),
            Self::InFlightQueueFull(addr) => write!(f, "in-flight queue full for {addr}"),
        }
    }
}

impl std::error::Error for TransportError {}

impl From<std::io::Error> for TransportError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

#[derive(Clone, Debug)]
struct FrameHeader {
    channel: Channel,
    flags: u16,
    packet_seq: u32,
    ack: u32,
    ack_bits: u32,
    ordered_seq: u32,
    payload_len: u16,
}

fn encode_frame(hdr: &FrameHeader, payload: &[u8]) -> Vec<u8> {
    let total = FRAME_HEADER_LEN + payload.len() + FRAME_TRAILER_LEN;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&WIRE_MAGIC);
    out.push(WIRE_VERSION);
    out.push(hdr.channel as u8);
    out.extend_from_slice(&hdr.flags.to_le_bytes());
    out.extend_from_slice(&hdr.packet_seq.to_le_bytes());
    out.extend_from_slice(&hdr.ack.to_le_bytes());
    out.extend_from_slice(&hdr.ack_bits.to_le_bytes());
    out.extend_from_slice(&hdr.ordered_seq.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(payload);
    let crc = crc32_ieee(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

fn decode_frame(bytes: &[u8], max_mtu: usize) -> Result<(FrameHeader, &[u8]), FrameDecodeErr> {
    if bytes.len() < FRAME_HEADER_LEN + FRAME_TRAILER_LEN {
        return Err(FrameDecodeErr::Malformed);
    }
    if bytes.len() > max_mtu {
        return Err(FrameDecodeErr::Malformed);
    }
    if bytes[0..4] != WIRE_MAGIC {
        return Err(FrameDecodeErr::Malformed);
    }
    if bytes[4] != WIRE_VERSION {
        return Err(FrameDecodeErr::Malformed);
    }
    let channel = Channel::from_u8(bytes[5]).ok_or(FrameDecodeErr::Malformed)?;
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    let packet_seq = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let ack = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let ack_bits = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let ordered_seq = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let payload_len = u16::from_le_bytes([bytes[24], bytes[25]]);

    let expected_total = FRAME_HEADER_LEN + usize::from(payload_len) + FRAME_TRAILER_LEN;
    if bytes.len() != expected_total {
        return Err(FrameDecodeErr::Malformed);
    }

    let body_end = FRAME_HEADER_LEN + usize::from(payload_len);
    let expected_crc = crc32_ieee(&bytes[..body_end]);
    let actual_crc = u32::from_le_bytes([
        bytes[body_end],
        bytes[body_end + 1],
        bytes[body_end + 2],
        bytes[body_end + 3],
    ]);
    if expected_crc != actual_crc {
        return Err(FrameDecodeErr::CrcMismatch);
    }

    Ok((
        FrameHeader {
            channel,
            flags,
            packet_seq,
            ack,
            ack_bits,
            ordered_seq,
            payload_len,
        },
        &bytes[FRAME_HEADER_LEN..body_end],
    ))
}

enum FrameDecodeErr {
    CrcMismatch,
    Malformed,
}

fn is_msg_size_error(e: &std::io::Error) -> bool {
    if e.kind() == ErrorKind::InvalidInput {
        return true;
    }
    match e.raw_os_error() {
        #[cfg(windows)]
        Some(10040) => true,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        Some(90) => true,
        #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "ios"))]
        Some(40) => true,
        _ => false,
    }
}

fn seq_gt(a: u32, b: u32) -> bool {
    a != b && (a.wrapping_sub(b) as i32) > 0
}

fn is_seq_acked(seq: u32, ack: u32, ack_bits: u32) -> bool {
    if ack == 0 || seq == 0 {
        return false;
    }
    if seq == ack {
        return true;
    }
    let diff = ack.wrapping_sub(seq);
    (1..=32).contains(&diff) && ((ack_bits & (1u32 << (diff - 1))) != 0)
}

const MAX_TRACKED_PACKET_SEQS: usize = 64;

struct PendingPacket {
    current_packet_seq: u32,
    packet_seqs: Vec<u32>,
    ordered_seq: u32,
    channel: Channel,
    flags: u16,
    payload: Vec<u8>,
    first_sent_at: Instant,
    last_sent_at: Instant,
    retries: u32,
}

struct PeerLinkState {
    next_packet_seq: u32,
    next_ordered_send_seq: u32,
    next_unordered_send_seq: u32,
    has_remote_ack: bool,
    remote_ack: u32,
    remote_ack_bits: u32,
    dirty_ack: bool,
    frames_since_ack: u32,
    next_ordered_recv_seq: u32,
    ordered_reorder_buf: BTreeMap<u32, (u32, Vec<u8>)>,
    seen_unordered: HashSet<u32>,
    seen_unordered_ring: VecDeque<u32>,
    in_flight: VecDeque<PendingPacket>,
    srtt_ms: f32,
    rtt_var_ms: f32,
    rto_ms: f32,
    has_rtt: bool,
    packets_sent: u64,
    packets_acked: u64,
    retransmits: u64,
    packets_dropped_crc: u64,
    last_heard: Instant,
    connected: bool,
}

impl PeerLinkState {
    fn new(initial_rto_ms: f32) -> Self {
        Self {
            next_packet_seq: 1,
            next_ordered_send_seq: 1,
            next_unordered_send_seq: 1,
            has_remote_ack: false,
            remote_ack: 0,
            remote_ack_bits: 0,
            dirty_ack: false,
            frames_since_ack: 0,
            next_ordered_recv_seq: 1,
            ordered_reorder_buf: BTreeMap::new(),
            seen_unordered: HashSet::new(),
            seen_unordered_ring: VecDeque::with_capacity(MAX_SEEN_UNORDERED),
            in_flight: VecDeque::new(),
            srtt_ms: 0.0,
            rtt_var_ms: 0.0,
            rto_ms: initial_rto_ms.clamp(40.0, 2000.0),
            has_rtt: false,
            packets_sent: 0,
            packets_acked: 0,
            retransmits: 0,
            packets_dropped_crc: 0,
            last_heard: Instant::now(),
            connected: true,
        }
    }

    fn alloc_packet_seq(&mut self) -> u32 {
        let s = self.next_packet_seq;
        self.next_packet_seq = self.next_packet_seq.wrapping_add(1).max(1);
        s
    }

    fn alloc_ordered_seq(&mut self) -> u32 {
        let s = self.next_ordered_send_seq;
        self.next_ordered_send_seq = self.next_ordered_send_seq.wrapping_add(1).max(1);
        s
    }

    fn alloc_unordered_seq(&mut self) -> u32 {
        let s = self.next_unordered_send_seq;
        self.next_unordered_send_seq = self.next_unordered_send_seq.wrapping_add(1).max(1);
        s
    }

    fn record_incoming_seq(&mut self, packet_seq: u32) {
        if packet_seq == 0 {
            return;
        }
        if !self.has_remote_ack {
            self.has_remote_ack = true;
            self.remote_ack = packet_seq;
            self.remote_ack_bits = 0;
        } else if seq_gt(packet_seq, self.remote_ack) {
            let shift = packet_seq.wrapping_sub(self.remote_ack);
            if shift < 32 {
                self.remote_ack_bits = (self.remote_ack_bits << shift) | (1u32 << (shift - 1));
            } else if shift == 32 {
                self.remote_ack_bits = 1u32 << 31;
            } else {
                self.remote_ack_bits = 0;
            }
            self.remote_ack = packet_seq;
        } else if packet_seq != self.remote_ack {
            let diff = self.remote_ack.wrapping_sub(packet_seq);
            if (1..=32).contains(&diff) {
                self.remote_ack_bits |= 1u32 << (diff - 1);
            }
        }
        self.dirty_ack = true;
        self.frames_since_ack = self.frames_since_ack.saturating_add(1);
    }

    fn apply_ack(&mut self, ack: u32, ack_bits: u32) {
        if ack == 0 || self.in_flight.is_empty() {
            return;
        }
        let mut remaining = VecDeque::with_capacity(self.in_flight.len());
        while let Some(pkt) = self.in_flight.pop_front() {
            if pkt
                .packet_seqs
                .iter()
                .any(|&seq| is_seq_acked(seq, ack, ack_bits))
            {
                self.packets_acked += 1;
                if pkt.retries == 0 {
                    let sample_ms = (pkt.first_sent_at.elapsed().as_secs_f32() * 1000.0).max(0.1);
                    if !self.has_rtt {
                        self.srtt_ms = sample_ms;
                        self.rtt_var_ms = sample_ms * 0.5;
                        self.has_rtt = true;
                    } else {
                        let err = (sample_ms - self.srtt_ms).abs();
                        self.rtt_var_ms = 0.75 * self.rtt_var_ms + 0.25 * err;
                        self.srtt_ms = 0.875 * self.srtt_ms + 0.125 * sample_ms;
                    }
                    self.rto_ms = (self.srtt_ms + 4.0 * self.rtt_var_ms).clamp(50.0, 2000.0);
                }
            } else {
                remaining.push_back(pkt);
            }
        }
        self.in_flight = remaining;
    }

    fn record_unordered_seen(&mut self, packet_seq: u32) -> bool {
        if self.seen_unordered.contains(&packet_seq) {
            return false;
        }
        if self.seen_unordered_ring.len() >= MAX_SEEN_UNORDERED {
            if let Some(old) = self.seen_unordered_ring.pop_front() {
                self.seen_unordered.remove(&old);
            }
        }
        self.seen_unordered.insert(packet_seq);
        self.seen_unordered_ring.push_back(packet_seq);
        true
    }

    fn stats(&self) -> PeerStats {
        PeerStats {
            rtt_ms: self.srtt_ms,
            jitter_ms: self.rtt_var_ms,
            rto_ms: self.rto_ms,
            packets_sent: self.packets_sent,
            packets_acked: self.packets_acked,
            retransmits: self.retransmits,
            packets_dropped_crc: self.packets_dropped_crc,
            connected: self.connected,
        }
    }
}

pub struct UdpMuxTransport {
    socket: UdpSocket,
    config: NetTransportConfig,
    peers: HashMap<SocketAddr, PeerLinkState>,
    recv_buf: Vec<u8>,
}

impl std::fmt::Debug for UdpMuxTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UdpMuxTransport")
            .field("local_addr", &self.socket.local_addr().ok())
            .field("peer_count", &self.peers.len())
            .finish()
    }
}

impl UdpMuxTransport {
    pub fn bind(addr: SocketAddr) -> Result<Self, TransportError> {
        Self::bind_with_config(addr, NetTransportConfig::default())
    }

    pub fn bind_with_config(
        addr: SocketAddr,
        config: NetTransportConfig,
    ) -> Result<Self, TransportError> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        let mtu = config.max_mtu.max(FRAME_HEADER_LEN + FRAME_TRAILER_LEN + 64);
        Ok(Self {
            socket,
            recv_buf: vec![0u8; mtu.max(65_536)],
            config,
            peers: HashMap::new(),
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.socket.local_addr()?)
    }

    fn max_payload(&self) -> usize {
        self.config
            .max_mtu
            .saturating_sub(FRAME_HEADER_LEN + FRAME_TRAILER_LEN)
    }

    /// Send a payload to `to` on `channel`. Returns the assigned `packet_seq`.
    pub fn send(
        &mut self,
        to: SocketAddr,
        channel: Channel,
        payload: &[u8],
    ) -> Result<u32, TransportError> {
        let max_payload = self.max_payload();
        if payload.len() > max_payload {
            return Err(TransportError::PayloadTooLarge {
                size: payload.len(),
                max: max_payload,
            });
        }

        let initial_rto = self.config.initial_rto_ms;
        let peer = self
            .peers
            .entry(to)
            .or_insert_with(|| PeerLinkState::new(initial_rto));
        peer.connected = true;

        if channel.is_reliable() && peer.in_flight.len() >= MAX_IN_FLIGHT {
            return Err(TransportError::InFlightQueueFull(to));
        }

        let packet_seq = peer.alloc_packet_seq();
        let ordered_seq = match channel {
            Channel::ReliableOrdered => peer.alloc_ordered_seq(),
            Channel::ReliableUnordered => peer.alloc_unordered_seq(),
            _ => 0,
        };

        let hdr = FrameHeader {
            channel,
            flags: 0,
            packet_seq,
            ack: peer.remote_ack,
            ack_bits: peer.remote_ack_bits,
            ordered_seq,
            payload_len: payload.len() as u16,
        };
        let frame = encode_frame(&hdr, payload);
        self.socket.send_to(&frame, to)?;

        peer.packets_sent += 1;
        peer.dirty_ack = false;
        peer.frames_since_ack = 0;

        if channel.is_reliable() {
            let now = Instant::now();
            peer.in_flight.push_back(PendingPacket {
                current_packet_seq: packet_seq,
                packet_seqs: vec![packet_seq],
                ordered_seq,
                channel,
                flags: 0,
                payload: payload.to_vec(),
                first_sent_at: now,
                last_sent_at: now,
                retries: 0,
            });
        }

        Ok(packet_seq)
    }

    /// Poll non-blocking socket, validate frames/CRCs, reorder reliable ordered packets,
    /// pump retransmissions, and flush pending acks.
    pub fn poll(&mut self) -> Result<Vec<TransportEvent>, TransportError> {
        let mut events = Vec::new();
        let max_mtu = self.config.max_mtu;
        let initial_rto = self.config.initial_rto_ms;

        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((n, from)) => {
                    if n > max_mtu {
                        continue;
                    }
                    let peer = self
                        .peers
                        .entry(from)
                        .or_insert_with(|| PeerLinkState::new(initial_rto));

                    let (hdr, payload) = match decode_frame(&self.recv_buf[..n], max_mtu) {
                        Ok(parsed) => parsed,
                        Err(FrameDecodeErr::CrcMismatch) => {
                            peer.packets_dropped_crc += 1;
                            continue;
                        }
                        Err(FrameDecodeErr::Malformed) => {
                            continue;
                        }
                    };

                    peer.last_heard = Instant::now();
                    peer.connected = true;
                    peer.apply_ack(hdr.ack, hdr.ack_bits);

                    let should_ack = (hdr.flags & FLAG_ACK_ONLY) == 0 && hdr.packet_seq != 0;

                    if (hdr.flags & FLAG_DISCONNECT) != 0 {
                        peer.connected = false;
                        peer.in_flight.clear();
                        peer.dirty_ack = false;
                        peer.frames_since_ack = 0;
                        events.push(TransportEvent::PeerDisconnected {
                            addr: from,
                            graceful: true,
                        });
                        continue;
                    }

                    if (hdr.flags & (FLAG_ACK_ONLY | FLAG_HEARTBEAT)) != 0
                        && hdr.payload_len == 0
                    {
                        if should_ack {
                            peer.record_incoming_seq(hdr.packet_seq);
                        }
                    } else {
                        match hdr.channel {
                            Channel::Unreliable => {
                                if should_ack {
                                    peer.record_incoming_seq(hdr.packet_seq);
                                }
                                events.push(TransportEvent::Packet(ReceivedPacket {
                                    from,
                                    channel: Channel::Unreliable,
                                    packet_seq: hdr.packet_seq,
                                    payload: payload.to_vec(),
                                }));
                            }
                            Channel::ReliableUnordered => {
                                if hdr.ordered_seq == 0 {
                                    continue;
                                }
                                if should_ack {
                                    peer.record_incoming_seq(hdr.packet_seq);
                                }
                                if peer.record_unordered_seen(hdr.ordered_seq) {
                                    events.push(TransportEvent::Packet(ReceivedPacket {
                                        from,
                                        channel: Channel::ReliableUnordered,
                                        packet_seq: hdr.packet_seq,
                                        payload: payload.to_vec(),
                                    }));
                                }
                            }
                            Channel::ReliableOrdered => {
                                if hdr.ordered_seq == 0 {
                                    continue;
                                }
                                if seq_gt(peer.next_ordered_recv_seq, hdr.ordered_seq) {
                                    // Already delivered; still ACK so sender stops retransmitting.
                                    if should_ack {
                                        peer.record_incoming_seq(hdr.packet_seq);
                                    }
                                } else if hdr.ordered_seq == peer.next_ordered_recv_seq {
                                    if should_ack {
                                        peer.record_incoming_seq(hdr.packet_seq);
                                    }
                                    events.push(TransportEvent::Packet(ReceivedPacket {
                                        from,
                                        channel: Channel::ReliableOrdered,
                                        packet_seq: hdr.packet_seq,
                                        payload: payload.to_vec(),
                                    }));
                                    peer.next_ordered_recv_seq =
                                        peer.next_ordered_recv_seq.wrapping_add(1).max(1);
                                    while let Some((seq, queued_payload)) =
                                        peer.ordered_reorder_buf.remove(&peer.next_ordered_recv_seq)
                                    {
                                        events.push(TransportEvent::Packet(ReceivedPacket {
                                            from,
                                            channel: Channel::ReliableOrdered,
                                            packet_seq: seq,
                                            payload: queued_payload,
                                        }));
                                        peer.next_ordered_recv_seq =
                                            peer.next_ordered_recv_seq.wrapping_add(1).max(1);
                                    }
                                } else if peer.ordered_reorder_buf.contains_key(&hdr.ordered_seq) {
                                    // Duplicate buffered packet; ACK without re-buffering.
                                    if should_ack {
                                        peer.record_incoming_seq(hdr.packet_seq);
                                    }
                                } else if peer.ordered_reorder_buf.len() < MAX_REORDER_BUFFER {
                                    peer.ordered_reorder_buf
                                        .insert(hdr.ordered_seq, (hdr.packet_seq, payload.to_vec()));
                                    if should_ack {
                                        peer.record_incoming_seq(hdr.packet_seq);
                                    }
                                }
                                // Else: reorder buffer is full — drop WITHOUT calling
                                // `record_incoming_seq` so sender never falsely ACKs it.
                            }
                            Channel::Control => {
                                if hdr.payload_len > 0 {
                                    if should_ack {
                                        peer.record_incoming_seq(hdr.packet_seq);
                                    }
                                    events.push(TransportEvent::Packet(ReceivedPacket {
                                        from,
                                        channel: Channel::Control,
                                        packet_seq: hdr.packet_seq,
                                        payload: payload.to_vec(),
                                    }));
                                }
                            }
                        }
                    }

                    if peer.frames_since_ack >= 16 {
                        let ack_hdr = FrameHeader {
                            channel: Channel::Control,
                            flags: FLAG_ACK_ONLY,
                            packet_seq: 0,
                            ack: peer.remote_ack,
                            ack_bits: peer.remote_ack_bits,
                            ordered_seq: 0,
                            payload_len: 0,
                        };
                        let ack_frame = encode_frame(&ack_hdr, &[]);
                        if self.socket.send_to(&ack_frame, from).is_ok() {
                            peer.dirty_ack = false;
                            peer.frames_since_ack = 0;
                        }
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    break;
                }
                Err(e) if e.kind() == ErrorKind::ConnectionReset || is_msg_size_error(&e) => {
                    continue;
                }
                Err(e) => return Err(TransportError::Io(e)),
            }
        }

        let max_retries = self.config.max_retries;
        let peer_timeout = self.config.peer_timeout;
        let mut timed_out_addrs = Vec::new();

        for (&addr, peer) in &mut self.peers {
            if !peer.connected {
                continue;
            }

            if peer.last_heard.elapsed() >= peer_timeout {
                peer.connected = false;
                peer.in_flight.clear();
                peer.dirty_ack = false;
                timed_out_addrs.push(addr);
                continue;
            }

            let mut failed = false;
            for idx in 0..peer.in_flight.len() {
                let (retries, last_sent_at) = {
                    let pkt = &peer.in_flight[idx];
                    (pkt.retries, pkt.last_sent_at)
                };
                let shift = retries.min(4);
                let backoff_ms = peer.rto_ms * (1u32 << shift) as f32;
                let rto_dur = Duration::from_secs_f32((backoff_ms / 1000.0).clamp(0.02, 10.0));
                if last_sent_at.elapsed() >= rto_dur {
                    if retries >= max_retries {
                        failed = true;
                        break;
                    }
                    let new_seq = peer.alloc_packet_seq();
                    let remote_ack = peer.remote_ack;
                    let remote_ack_bits = peer.remote_ack_bits;
                    let pkt = &mut peer.in_flight[idx];
                    let hdr = FrameHeader {
                        channel: pkt.channel,
                        flags: pkt.flags,
                        packet_seq: new_seq,
                        ack: remote_ack,
                        ack_bits: remote_ack_bits,
                        ordered_seq: pkt.ordered_seq,
                        payload_len: pkt.payload.len() as u16,
                    };
                    let frame = encode_frame(&hdr, &pkt.payload);
                    if self.socket.send_to(&frame, addr).is_ok() {
                        pkt.current_packet_seq = new_seq;
                        if pkt.packet_seqs.len() >= MAX_TRACKED_PACKET_SEQS {
                            pkt.packet_seqs.remove(0);
                        }
                        pkt.packet_seqs.push(new_seq);
                        pkt.retries += 1;
                        pkt.last_sent_at = Instant::now();
                        peer.retransmits += 1;
                        peer.packets_sent += 1;
                        peer.dirty_ack = false;
                        peer.frames_since_ack = 0;
                    }
                }
            }

            if failed {
                peer.connected = false;
                peer.in_flight.clear();
                peer.dirty_ack = false;
                peer.frames_since_ack = 0;
                timed_out_addrs.push(addr);
                continue;
            }

            if peer.dirty_ack {
                let hdr = FrameHeader {
                    channel: Channel::Control,
                    flags: FLAG_ACK_ONLY,
                    packet_seq: 0,
                    ack: peer.remote_ack,
                    ack_bits: peer.remote_ack_bits,
                    ordered_seq: 0,
                    payload_len: 0,
                };
                let frame = encode_frame(&hdr, &[]);
                if self.socket.send_to(&frame, addr).is_ok() {
                    peer.dirty_ack = false;
                    peer.frames_since_ack = 0;
                }
            }
        }

        for addr in timed_out_addrs {
            events.push(TransportEvent::PeerDisconnected {
                addr,
                graceful: false,
            });
        }

        Ok(events)
    }

    pub fn disconnect_peer(&mut self, addr: SocketAddr) {
        if let Some(peer) = self.peers.get_mut(&addr) {
            if peer.connected {
                let hdr = FrameHeader {
                    channel: Channel::Control,
                    flags: FLAG_DISCONNECT,
                    packet_seq: peer.alloc_packet_seq(),
                    ack: peer.remote_ack,
                    ack_bits: peer.remote_ack_bits,
                    ordered_seq: 0,
                    payload_len: 0,
                };
                let frame = encode_frame(&hdr, &[]);
                let _ = self.socket.send_to(&frame, addr);
                peer.connected = false;
                peer.in_flight.clear();
                peer.dirty_ack = false;
                peer.frames_since_ack = 0;
            }
        }
    }

    pub fn disconnect_all(&mut self) {
        let addrs: Vec<SocketAddr> = self
            .peers
            .iter()
            .filter_map(|(&a, p)| if p.connected { Some(a) } else { None })
            .collect();
        for addr in addrs {
            self.disconnect_peer(addr);
        }
    }

    pub fn peer_stats(&self, addr: SocketAddr) -> Option<PeerStats> {
        self.peers.get(&addr).map(PeerLinkState::stats)
    }
}

impl Drop for UdpMuxTransport {
    fn drop(&mut self) {
        self.disconnect_all();
    }
}

#[derive(Debug)]
pub struct UdpPeerTransport {
    mux: UdpMuxTransport,
    remote: SocketAddr,
}

impl UdpPeerTransport {
    pub fn connect(bind_addr: SocketAddr, remote_addr: SocketAddr) -> Result<Self, TransportError> {
        let mux = UdpMuxTransport::bind(bind_addr)?;
        Ok(Self {
            mux,
            remote: remote_addr,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        self.mux.local_addr()
    }

    pub fn remote_addr(&self) -> SocketAddr {
        self.remote
    }

    pub fn send(&mut self, channel: Channel, payload: &[u8]) -> Result<u32, TransportError> {
        self.mux.send(self.remote, channel, payload)
    }

    pub fn poll(&mut self) -> Result<Vec<TransportEvent>, TransportError> {
        self.mux.poll()
    }

    pub fn stats(&self) -> Option<PeerStats> {
        self.mux.peer_stats(self.remote)
    }

    pub fn disconnect(&mut self) {
        self.mux.disconnect_peer(self.remote);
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
    fn loopback_reliable_ordered_unordered_and_unreliable() {
        let mut server = UdpMuxTransport::bind(loopback_ephemeral()).expect("bind server");
        let mut client = UdpMuxTransport::bind(loopback_ephemeral()).expect("bind client");
        let server_addr = server.local_addr().unwrap();
        let client_addr = client.local_addr().unwrap();

        for i in 0..8u32 {
            let msg = format!("ordered-{i}");
            client
                .send(server_addr, Channel::ReliableOrdered, msg.as_bytes())
                .unwrap();
        }
        client
            .send(server_addr, Channel::ReliableUnordered, b"unordered-a")
            .unwrap();
        client
            .send(server_addr, Channel::Unreliable, b"unreliable-ping")
            .unwrap();

        let mut received_ordered = Vec::new();
        let mut got_unordered = false;
        let mut got_unreliable = false;

        for _ in 0..20 {
            for ev in server.poll().unwrap() {
                if let TransportEvent::Packet(pkt) = ev {
                    match pkt.channel {
                        Channel::ReliableOrdered => {
                            received_ordered.push(String::from_utf8(pkt.payload).unwrap());
                        }
                        Channel::ReliableUnordered => {
                            if pkt.payload == b"unordered-a" {
                                got_unordered = true;
                            }
                        }
                        Channel::Unreliable => {
                            if pkt.payload == b"unreliable-ping" {
                                got_unreliable = true;
                            }
                        }
                        Channel::Control => {}
                    }
                }
            }
            let _ = client.poll().unwrap();
            if received_ordered.len() == 8 && got_unordered && got_unreliable {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        let expected: Vec<String> = (0..8).map(|i| format!("ordered-{i}")).collect();
        assert_eq!(received_ordered, expected);
        assert!(got_unordered);
        assert!(got_unreliable);

        let _ = server.poll().unwrap();
        let _ = client.poll().unwrap();
        let stats = client.peer_stats(server_addr).unwrap();
        assert!(stats.packets_acked >= 9, "reliable packets should be acked");
        assert!(stats.rtt_ms >= 0.0 && stats.rtt_ms.is_finite());
        let srv_stats = server.peer_stats(client_addr).unwrap();
        assert!(srv_stats.connected);
    }

    #[test]
    fn crc32_corruption_and_mtu_guard() {
        let mut a = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let mut b = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let b_addr = b.local_addr().unwrap();

        let oversized = vec![0xABu8; MAX_PAYLOAD_BYTES + 1];
        let err = a
            .send(b_addr, Channel::ReliableOrdered, &oversized)
            .unwrap_err();
        assert!(matches!(err, TransportError::PayloadTooLarge { .. }));

        // Send a raw UDP datagram with valid header but corrupted CRC-32 trailer.
        let hdr = FrameHeader {
            channel: Channel::Unreliable,
            flags: 0,
            packet_seq: 1,
            ack: 0,
            ack_bits: 0,
            ordered_seq: 0,
            payload_len: 4,
        };
        let mut bad_frame = encode_frame(&hdr, b"test");
        let last = bad_frame.len() - 1;
        bad_frame[last] ^= 0xFF;

        let raw_sender = UdpSocket::bind(loopback_ephemeral()).unwrap();
        let raw_addr = raw_sender.local_addr().unwrap();
        raw_sender.send_to(&bad_frame, b_addr).unwrap();

        std::thread::sleep(Duration::from_millis(5));
        let events = b.poll().unwrap();
        assert!(events.is_empty(), "corrupted CRC packet must be dropped");
        let stats = b.peer_stats(raw_addr).unwrap();
        assert_eq!(stats.packets_dropped_crc, 1);
    }

    #[test]
    fn retransmission_and_graceful_drop_disconnect() {
        let cfg = NetTransportConfig {
            initial_rto_ms: 45.0,
            ..Default::default()
        };
        let mut sender = UdpMuxTransport::bind_with_config(loopback_ephemeral(), cfg).unwrap();
        let receiver = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let recv_addr = receiver.local_addr().unwrap();
        let sender_addr = sender.local_addr().unwrap();

        // Send reliable packet while receiver isn't polling/acking yet.
        sender
            .send(recv_addr, Channel::ReliableOrdered, b"retry-me")
            .unwrap();
        std::thread::sleep(Duration::from_millis(60));
        let _ = sender.poll().unwrap();
        let stats_before_ack = sender.peer_stats(recv_addr).unwrap();
        assert!(
            stats_before_ack.retransmits >= 1,
            "unacked reliable packet should retransmit"
        );

        let mut receiver = receiver;
        let mut got_payload = false;
        for _ in 0..10 {
            for ev in receiver.poll().unwrap() {
                if let TransportEvent::Packet(pkt) = ev {
                    if pkt.payload == b"retry-me" {
                        got_payload = true;
                    }
                }
            }
            let _ = sender.poll().unwrap();
            if got_payload {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(got_payload);

        // Dropping sender must send FLAG_DISCONNECT gracefully.
        drop(sender);
        std::thread::sleep(Duration::from_millis(5));
        let events = receiver.poll().unwrap();
        assert!(
            events.iter().any(|ev| matches!(
                ev,
                TransportEvent::PeerDisconnected {
                    addr,
                    graceful: true
                } if *addr == sender_addr
            )),
            "expected graceful disconnect from dropped peer, got {events:?}"
        );
    }

    #[test]
    fn out_of_order_reliable_ordered_reorders_without_unreliable_hol_blocking() {
        let mut receiver = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let recv_addr = receiver.local_addr().unwrap();
        let raw = UdpSocket::bind(loopback_ephemeral()).unwrap();

        // Simulate Unreliable packet_seq=1 lost, packet_seq=2 (ordered_seq=2) arriving BEFORE packet_seq=3 (ordered_seq=1).
        let pkt_ord_2 = encode_frame(
            &FrameHeader {
                channel: Channel::ReliableOrdered,
                flags: 0,
                packet_seq: 2,
                ack: 0,
                ack_bits: 0,
                ordered_seq: 2,
                payload_len: 3,
            },
            b"two",
        );
        let pkt_ord_1 = encode_frame(
            &FrameHeader {
                channel: Channel::ReliableOrdered,
                flags: 0,
                packet_seq: 3,
                ack: 0,
                ack_bits: 0,
                ordered_seq: 1,
                payload_len: 3,
            },
            b"one",
        );

        raw.send_to(&pkt_ord_2, recv_addr).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let ev1 = receiver.poll().unwrap();
        assert!(
            ev1.is_empty(),
            "ordered_seq=2 must wait in reorder buffer until ordered_seq=1 arrives"
        );

        raw.send_to(&pkt_ord_1, recv_addr).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let ev2 = receiver.poll().unwrap();
        let msgs: Vec<Vec<u8>> = ev2
            .into_iter()
            .filter_map(|e| match e {
                TransportEvent::Packet(p) => Some(p.payload),
                _ => None,
            })
            .collect();
        assert_eq!(msgs, vec![b"one".to_vec(), b"two".to_vec()]);
    }

    #[test]
    fn oversized_udp_datagram_does_not_abort_poll_and_serves_valid_traffic() {
        let mut server = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let server_addr = server.local_addr().unwrap();

        let attacker = UdpSocket::bind(loopback_ephemeral()).unwrap();
        attacker.send_to(&vec![0xFFu8; 1300], server_addr).unwrap();
        attacker.send_to(&vec![0xAAu8; 4096], server_addr).unwrap();

        let mut client = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        client
            .send(server_addr, Channel::ReliableOrdered, b"valid-after-jumbo")
            .unwrap();

        let mut got_valid = false;
        for _ in 0..10 {
            let events = server
                .poll()
                .expect("oversized datagram must not cause TransportError::Io");
            for ev in events {
                if let TransportEvent::Packet(pkt) = ev {
                    if pkt.payload == b"valid-after-jumbo" {
                        got_valid = true;
                    }
                }
            }
            if got_valid {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(got_valid, "server must continue serving valid traffic");
    }

    #[test]
    fn reliable_ordered_over_256_out_of_order_delivers_all_and_drops_beyond_cap_without_ack() {
        let mut server = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let mut client = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let server_addr = server.local_addr().unwrap();
        let client_addr = client.local_addr().unwrap();

        let proxy = UdpSocket::bind(loopback_ephemeral()).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        // Send 280 ReliableOrdered packets through proxy, holding ordered_seq=1 until 2..=280 arrive.
        for i in 1..=280u32 {
            client
                .send(proxy_addr, Channel::ReliableOrdered, &i.to_le_bytes())
                .unwrap();
        }

        let mut held_seq1: Option<Vec<u8>> = None;
        let mut delivered: Vec<u32> = Vec::new();
        let mut buf = [0u8; 4096];

        for step in 0..40 {
            loop {
                match proxy.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let pkt = buf[..n].to_vec();
                        if from == client_addr {
                            if let Ok((hdr, _)) = decode_frame(&pkt, MAX_MTU_BYTES) {
                                if hdr.channel == Channel::ReliableOrdered && hdr.ordered_seq == 1 {
                                    if held_seq1.is_none() {
                                        held_seq1 = Some(pkt);
                                    }
                                    continue;
                                }
                            }
                            let _ = proxy.send_to(&pkt, server_addr);
                        } else {
                            let _ = proxy.send_to(&pkt, client_addr);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                        ) =>
                    {
                        break;
                    }
                    Err(e) => panic!("proxy recv error: {e}"),
                }
            }

            if step == 12 {
                if let Some(pkt1) = held_seq1.take() {
                    let _ = proxy.send_to(&pkt1, server_addr);
                }
            }

            for ev in server.poll().unwrap() {
                if let TransportEvent::Packet(pkt) = ev {
                    if pkt.channel == Channel::ReliableOrdered && pkt.payload.len() == 4 {
                        delivered.push(u32::from_le_bytes([
                            pkt.payload[0],
                            pkt.payload[1],
                            pkt.payload[2],
                            pkt.payload[3],
                        ]));
                    }
                }
            }
            let _ = client.poll().unwrap();
            if delivered.len() == 280 {
                break;
            }
            std::thread::sleep(Duration::from_millis(3));
        }

        let expected: Vec<u32> = (1..=280).collect();
        assert_eq!(
            delivered, expected,
            "all 280/280 ReliableOrdered packets must be delivered strictly in order"
        );

        // Also verify that when ordered_reorder_buf IS full (> MAX_REORDER_BUFFER),
        // overflow packets are dropped WITHOUT advancing remote_ack / false-ACKing.
        let mut rx = UdpMuxTransport::bind(loopback_ephemeral()).unwrap();
        let rx_addr = rx.local_addr().unwrap();
        let raw = UdpSocket::bind(loopback_ephemeral()).unwrap();
        let raw_addr = raw.local_addr().unwrap();

        for ord in 2..=(MAX_REORDER_BUFFER as u32 + 1) {
            let f = encode_frame(
                &FrameHeader {
                    channel: Channel::ReliableOrdered,
                    flags: 0,
                    packet_seq: ord,
                    ack: 0,
                    ack_bits: 0,
                    ordered_seq: ord,
                    payload_len: 1,
                },
                &[1],
            );
            raw.send_to(&f, rx_addr).unwrap();
            if ord % 64 == 0 {
                let _ = rx.poll().unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(3));
        let _ = rx.poll().unwrap();

        let overflow_seq = MAX_REORDER_BUFFER as u32 + 2;
        let overflow_frame = encode_frame(
            &FrameHeader {
                channel: Channel::ReliableOrdered,
                flags: 0,
                packet_seq: overflow_seq,
                ack: 0,
                ack_bits: 0,
                ordered_seq: overflow_seq,
                payload_len: 1,
            },
            &[9],
        );
        raw.send_to(&overflow_frame, rx_addr).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let _ = rx.poll().unwrap();

        let peer = rx.peers.get(&raw_addr).unwrap();
        assert_eq!(peer.ordered_reorder_buf.len(), MAX_REORDER_BUFFER);
        assert_eq!(
            peer.remote_ack,
            MAX_REORDER_BUFFER as u32 + 1,
            "overflow packet must NOT be recorded in remote_ack"
        );
    }

    #[test]
    fn burst_over_33_reliable_ordered_0_loss_acks_all_without_retransmit_storm() {
        let cfg = NetTransportConfig {
            initial_rto_ms: 50.0,
            max_retries: 4,
            ..Default::default()
        };
        let mut server = UdpMuxTransport::bind_with_config(loopback_ephemeral(), cfg.clone()).unwrap();
        let mut client = UdpMuxTransport::bind_with_config(loopback_ephemeral(), cfg).unwrap();
        let server_addr = server.local_addr().unwrap();

        // Send 128 ReliableOrdered packets in a tight burst with 0% loss before receiver polls.
        for i in 1..=128u32 {
            client
                .send(server_addr, Channel::ReliableOrdered, &i.to_le_bytes())
                .unwrap();
        }

        let mut delivered = Vec::new();
        for _ in 0..40 {
            for ev in server.poll().unwrap() {
                if let TransportEvent::Packet(pkt) = ev {
                    if pkt.channel == Channel::ReliableOrdered && pkt.payload.len() == 4 {
                        delivered.push(u32::from_le_bytes([
                            pkt.payload[0],
                            pkt.payload[1],
                            pkt.payload[2],
                            pkt.payload[3],
                        ]));
                    }
                }
            }
            for ev in client.poll().unwrap() {
                if let TransportEvent::PeerDisconnected { .. } = ev {
                    panic!("healthy peer must not disconnect on 0%-loss reliable burst: {ev:?}");
                }
            }
            if delivered.len() == 128
                && client
                    .peer_stats(server_addr)
                    .is_some_and(|s| s.packets_acked == 128)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        let expected: Vec<u32> = (1..=128).collect();
        assert_eq!(delivered, expected, "all 128/128 packets must deliver in order");
        let stats = client.peer_stats(server_addr).unwrap();
        assert!(stats.connected, "peer must stay connected");
        assert_eq!(stats.packets_acked, 128, "all 128/128 packets must be ACKed");
        assert_eq!(
            stats.retransmits, 0,
            "0%-loss burst with intermediate ACK flush must require 0 retransmits"
        );
    }

    #[test]
    fn reliable_retransmission_beyond_32_unreliable_window_acks_and_delivers() {
        let cfg = NetTransportConfig {
            initial_rto_ms: 45.0,
            max_retries: 6,
            ..Default::default()
        };
        let mut server = UdpMuxTransport::bind_with_config(loopback_ephemeral(), cfg.clone()).unwrap();
        let mut client = UdpMuxTransport::bind_with_config(loopback_ephemeral(), cfg).unwrap();
        let server_addr = server.local_addr().unwrap();
        let client_addr = client.local_addr().unwrap();

        let proxy = UdpSocket::bind(loopback_ephemeral()).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        // Send 1 ReliableOrdered and 1 ReliableUnordered packet; proxy will drop both initial transmissions.
        client
            .send(proxy_addr, Channel::ReliableOrdered, b"rel-ord-1")
            .unwrap();
        client
            .send(proxy_addr, Channel::ReliableUnordered, b"rel-unord-1")
            .unwrap();

        let mut buf = [0u8; 4096];
        let mut dropped_ord = false;
        let mut dropped_unord = false;

        let mut pump_proxy =
            |drop_initial_reliable: bool, d_ord: &mut bool, d_unord: &mut bool| loop {
                match proxy.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let pkt = &buf[..n];
                        if from == client_addr {
                            if drop_initial_reliable {
                                if let Ok((hdr, _)) = decode_frame(pkt, MAX_MTU_BYTES) {
                                    if hdr.channel == Channel::ReliableOrdered && !*d_ord {
                                        *d_ord = true;
                                        continue;
                                    }
                                    if hdr.channel == Channel::ReliableUnordered && !*d_unord {
                                        *d_unord = true;
                                        continue;
                                    }
                                }
                            }
                            let _ = proxy.send_to(pkt, server_addr);
                        } else {
                            let _ = proxy.send_to(pkt, client_addr);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                        ) =>
                    {
                        break;
                    }
                    Err(e) => panic!("proxy recv error: {e}"),
                }
            };

        pump_proxy(true, &mut dropped_ord, &mut dropped_unord);
        assert!(dropped_ord && dropped_unord);

        // Advance server's remote_ack > 32 ahead with Unreliable packets before RTO fires.
        for i in 0..45u32 {
            client
                .send(proxy_addr, Channel::Unreliable, &i.to_le_bytes())
                .unwrap();
        }
        pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
        let _ = server.poll().unwrap();
        pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
        let _ = client.poll().unwrap();

        // Now wait for RTO retransmission (fresh packet_seq) and verify delivery + deduplication + ACK.
        let mut ordered_deliveries = Vec::new();
        let mut unordered_deliveries = Vec::new();
        for _ in 0..40 {
            for ev in client.poll().unwrap() {
                if let TransportEvent::PeerDisconnected { .. } = ev {
                    panic!("peer must not disconnect during retransmission beyond 32 window: {ev:?}");
                }
            }
            pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
            for ev in server.poll().unwrap() {
                if let TransportEvent::Packet(pkt) = ev {
                    match pkt.channel {
                        Channel::ReliableOrdered => ordered_deliveries.push(pkt.payload),
                        Channel::ReliableUnordered => unordered_deliveries.push(pkt.payload),
                        _ => {}
                    }
                }
            }
            pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
            for ev in client.poll().unwrap() {
                if let TransportEvent::PeerDisconnected { .. } = ev {
                    panic!("peer must not disconnect: {ev:?}");
                }
            }
            if ordered_deliveries.len() == 1
                && unordered_deliveries.len() == 1
                && client
                    .peer_stats(proxy_addr)
                    .is_some_and(|s| s.packets_acked == 2)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        // Extra sleep + poll to ensure no duplicate delivery or late disconnect.
        std::thread::sleep(Duration::from_millis(80));
        let _ = client.poll().unwrap();
        pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
        for ev in server.poll().unwrap() {
            if let TransportEvent::Packet(pkt) = ev {
                match pkt.channel {
                    Channel::ReliableOrdered => ordered_deliveries.push(pkt.payload),
                    Channel::ReliableUnordered => unordered_deliveries.push(pkt.payload),
                    _ => {}
                }
            }
        }
        pump_proxy(false, &mut dropped_ord, &mut dropped_unord);
        let _ = client.poll().unwrap();

        assert_eq!(ordered_deliveries, vec![b"rel-ord-1".to_vec()]);
        assert_eq!(unordered_deliveries, vec![b"rel-unord-1".to_vec()]);
        let stats = client.peer_stats(proxy_addr).unwrap();
        assert!(stats.connected, "peer must remain connected");
        assert_eq!(stats.packets_acked, 2, "both reliable packets must be ACKed");
        assert!(stats.retransmits >= 2, "both dropped packets must have retransmitted");
    }
}
