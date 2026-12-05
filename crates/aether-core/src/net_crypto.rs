//! Audited RustCrypto-backed cryptography and authenticated session layer for ETAS v12.
//!
//! Primitives are provided exclusively by audited MIT/Apache-2.0 crates:
//! - `getrandom` for OS CSPRNG randomness (no hard-coded keys)
//! - `chacha20poly1305` for RFC 8439 ChaCha20-Poly1305 AEAD
//! - `x25519-dalek` for RFC 7748 X25519 key agreement (ephemeral + static server identity)
//! - `hkdf`, `hmac`, and `sha2` for RFC 5869 HKDF-SHA256 and HMAC-SHA256
//! - `subtle` for constant-time comparison and `zeroize` for key wiping on drop
//!
//! Protocol layer on top:
//! - Zeroizing [`SessionSecret`] and X25519 static [`ServerIdentityKey`]
//! - Server-secret-signed, session-bound [`SessionToken`] for reconnect / session resumption
//! - Directional [`SessionCipher`] key schedule with monotonic `u64` nonces and 64-packet
//!   sliding-window anti-replay protection

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::fmt;
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroize;

type HmacSha256 = Hmac<Sha256>;

/// Cryptographic error returned by key exchange, AEAD, or token verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// AEAD authentication tag verification failed or ciphertext was truncated.
    AuthFailed,
    /// X25519 shared secret was non-contributory (low-order peer public key).
    LowOrderPoint,
    /// Packet nonce was already seen or fell outside the anti-replay window.
    ReplayDetected,
    /// Send nonce counter reached exhaustion.
    NonceExhausted,
    /// Token signature is invalid.
    InvalidToken,
    /// Token is past its expiration timestamp.
    TokenExpired,
    /// Binary token encoding is malformed.
    MalformedEncoding(&'static str),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AuthFailed => f.write_str("AEAD authentication failed"),
            Self::LowOrderPoint => f.write_str("X25519 peer public key is a low-order point"),
            Self::ReplayDetected => f.write_str("replayed or stale packet nonce rejected"),
            Self::NonceExhausted => f.write_str("session nonce counter exhausted"),
            Self::InvalidToken => f.write_str("invalid session token signature"),
            Self::TokenExpired => f.write_str("session token expired"),
            Self::MalformedEncoding(msg) => write!(f, "malformed crypto encoding: {msg}"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// Generate 32 cryptographically random bytes from the OS CSPRNG (`getrandom`).
pub fn random_bytes_32() -> [u8; 32] {
    let mut out = [0u8; 32];
    getrandom::fill(&mut out).expect("OS CSPRNG failure");
    out
}

/// Generate 16 cryptographically random bytes from the OS CSPRNG (`getrandom`).
pub fn random_bytes_16() -> [u8; 16] {
    let mut out = [0u8; 16];
    getrandom::fill(&mut out).expect("OS CSPRNG failure");
    out
}

/// Generate a cryptographically random `u64` from the OS CSPRNG (`getrandom`).
pub fn random_u64() -> u64 {
    let mut out = [0u8; 8];
    getrandom::fill(&mut out).expect("OS CSPRNG failure");
    u64::from_le_bytes(out)
}

/// Constant-time byte-slice equality via `subtle::ConstantTimeEq`.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// Truncate `s` to at most `max_bytes` UTF-8 bytes without splitting a multi-byte character.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Server static X25519 identity key pair for authenticating public matchmaking servers.
#[derive(Clone)]
pub struct ServerIdentityKey {
    private: SessionSecret,
    public: [u8; 32],
}

impl ServerIdentityKey {
    pub fn generate() -> Self {
        Self::from_private_bytes(random_bytes_32())
    }

    pub fn from_private_bytes(private: [u8; 32]) -> Self {
        let public = x25519_public_key(&private);
        Self {
            private: SessionSecret::from_bytes(private),
            public,
        }
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.public
    }

    pub fn dh(&self, peer_public: &[u8; 32]) -> Result<[u8; 32], CryptoError> {
        x25519_diffie_hellman(self.private.as_bytes(), peer_public)
    }
}

impl fmt::Debug for ServerIdentityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerIdentityKey")
            .field("public", &self.public)
            .field("private", &"[REDACTED]")
            .finish()
    }
}

/// 256-bit session secret zeroized in memory on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionSecret([u8; 32]);

impl SessionSecret {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn generate() -> Self {
        Self(random_bytes_32())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for SessionSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionSecret([REDACTED])")
    }
}

impl Drop for SessionSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

// ============================================================================
// Audited Primitives Wrappers (HMAC-SHA256, HKDF-SHA256, X25519, ChaCha20-Poly1305)
// ============================================================================

/// Compute HMAC-SHA256(key, data) via RustCrypto `hmac` + `sha2`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// RFC 5869 HKDF-Extract(salt, ikm) -> PRK via RustCrypto `hkdf` + `sha2`.
pub fn hkdf_sha256_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let salt_opt = if salt.is_empty() { None } else { Some(salt) };
    let (prk, _) = Hkdf::<Sha256>::extract(salt_opt, ikm);
    let mut out = [0u8; 32];
    out.copy_from_slice(&prk);
    out
}

/// RFC 5869 HKDF-Expand(prk, info, okm_len) -> OKM via RustCrypto `hkdf` + `sha2`.
pub fn hkdf_sha256_expand(prk: &[u8; 32], info: &[u8], okm_len: usize) -> Vec<u8> {
    let hk = Hkdf::<Sha256>::from_prk(prk).expect("32-byte SHA-256 PRK is always valid");
    let mut okm = vec![0u8; okm_len];
    hk.expand(info, &mut okm)
        .expect("HKDF output length within RFC 5869 limit");
    okm
}

/// Compute an RFC 7748 X25519 public key from a 32-byte secret scalar via `x25519-dalek`.
pub fn x25519_public_key(secret: &[u8; 32]) -> [u8; 32] {
    let sk = StaticSecret::from(*secret);
    PublicKey::from(&sk).to_bytes()
}

/// Compute an RFC 7748 X25519 shared secret via `x25519-dalek`, rejecting low-order points.
pub fn x25519_diffie_hellman(
    secret: &[u8; 32],
    peer_public: &[u8; 32],
) -> Result<[u8; 32], CryptoError> {
    let sk = StaticSecret::from(*secret);
    let pk = PublicKey::from(*peer_public);
    let shared = sk.diffie_hellman(&pk);
    if !shared.was_contributory() {
        return Err(CryptoError::LowOrderPoint);
    }
    Ok(shared.to_bytes())
}

/// Seal `plaintext` with RFC 8439 ChaCha20-Poly1305 via RustCrypto `chacha20poly1305`.
/// Returns `ciphertext || tag[16]`.
pub fn aead_seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    cipher
        .encrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("ChaCha20-Poly1305 encrypt within bounds")
}

/// Open `ciphertext_and_tag` with RFC 8439 ChaCha20-Poly1305 via RustCrypto `chacha20poly1305`.
pub fn aead_open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    cipher
        .decrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: ciphertext_and_tag,
                aad,
            },
        )
        .map_err(|_| CryptoError::AuthFailed)
}

// ============================================================================
// Signed SessionToken (Server-Minted Reconnect / Authorization Credential)
// ============================================================================

/// Privilege flag indicating host/steward authority on the session.
pub const TOKEN_ROLE_PRIVILEGED: u8 = 0x01;

const TOKEN_DOMAIN: &[u8] = b"aether-etas-v12-token";

/// Server-minted HMAC-SHA256 signed session token for reconnect and role checks.
///
/// Signed exclusively with a server-only CSPRNG secret (`token_secret`, never shared with clients)
/// and bound to the authenticated `session_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionToken {
    pub client_id: u32,
    pub session_id: u64,
    pub player_name: String,
    pub issued_unix_s: u64,
    pub expires_unix_s: u64,
    pub role_flags: u8,
    pub nonce: [u8; 16],
    pub mac: [u8; 32],
}

impl SessionToken {
    fn mac_payload(
        client_id: u32,
        session_id: u64,
        player_name: &str,
        issued_unix_s: u64,
        expires_unix_s: u64,
        role_flags: u8,
        nonce: &[u8; 16],
    ) -> Vec<u8> {
        let name_str = truncate_utf8(player_name, 64);
        let name_bytes = name_str.as_bytes();
        let mut buf =
            Vec::with_capacity(TOKEN_DOMAIN.len() + 4 + 8 + 2 + name_bytes.len() + 16 + 1 + 16);
        buf.extend_from_slice(TOKEN_DOMAIN);
        buf.extend_from_slice(&client_id.to_le_bytes());
        buf.extend_from_slice(&session_id.to_le_bytes());
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(&issued_unix_s.to_le_bytes());
        buf.extend_from_slice(&expires_unix_s.to_le_bytes());
        buf.push(role_flags);
        buf.extend_from_slice(nonce);
        buf
    }

    /// Mint a new signed token using the server-only 32-byte `token_secret` (never the shared room key).
    pub fn mint(
        server_token_secret: &[u8; 32],
        client_id: u32,
        session_id: u64,
        player_name: impl Into<String>,
        issued_unix_s: u64,
        ttl_s: u64,
        role_flags: u8,
    ) -> Self {
        let raw_name = player_name.into();
        let player_name = truncate_utf8(&raw_name, 64).to_string();
        let expires_unix_s = issued_unix_s.saturating_add(ttl_s);
        let nonce = random_bytes_16();
        let payload = Self::mac_payload(
            client_id,
            session_id,
            &player_name,
            issued_unix_s,
            expires_unix_s,
            role_flags,
            &nonce,
        );
        let mac = hmac_sha256(server_token_secret, &payload);
        Self {
            client_id,
            session_id,
            player_name,
            issued_unix_s,
            expires_unix_s,
            role_flags,
            nonce,
            mac,
        }
    }

    /// Verify token signature (constant-time), optional `expected_session_id` binding (constant-time),
    /// and expiration at `now_unix_s`.
    pub fn verify(
        &self,
        server_token_secret: &[u8; 32],
        expected_session_id: Option<u64>,
        now_unix_s: u64,
    ) -> Result<(), CryptoError> {
        let payload = Self::mac_payload(
            self.client_id,
            self.session_id,
            &self.player_name,
            self.issued_unix_s,
            self.expires_unix_s,
            self.role_flags,
            &self.nonce,
        );
        let expected = hmac_sha256(server_token_secret, &payload);
        let mac_ok = ct_eq(&expected, &self.mac);
        let session_ok = match expected_session_id {
            Some(sid) => ct_eq(&self.session_id.to_le_bytes(), &sid.to_le_bytes()),
            None => true,
        };
        if !(mac_ok && session_ok) {
            return Err(CryptoError::InvalidToken);
        }
        if now_unix_s > self.expires_unix_s {
            return Err(CryptoError::TokenExpired);
        }
        Ok(())
    }

    /// Constant-time equality comparison of two serialized tokens.
    pub fn ct_eq(&self, other: &Self) -> bool {
        ct_eq(&self.encode(), &other.encode())
    }

    pub fn is_privileged(&self) -> bool {
        (self.role_flags & TOKEN_ROLE_PRIVILEGED) != 0
    }

    /// Compact binary encoding of the token.
    pub fn encode(&self) -> Vec<u8> {
        let name_str = truncate_utf8(&self.player_name, 64);
        let name_bytes = name_str.as_bytes();
        let name_len = name_bytes.len();
        let mut out = Vec::with_capacity(4 + 8 + 2 + name_len + 16 + 1 + 16 + 32);
        out.extend_from_slice(&self.client_id.to_le_bytes());
        out.extend_from_slice(&self.session_id.to_le_bytes());
        out.extend_from_slice(&(name_len as u16).to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&self.issued_unix_s.to_le_bytes());
        out.extend_from_slice(&self.expires_unix_s.to_le_bytes());
        out.push(self.role_flags);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.mac);
        out
    }

    /// Decode a binary-encoded session token.
    pub fn decode(bytes: &[u8]) -> Result<(Self, usize), CryptoError> {
        if bytes.len() < 14 {
            return Err(CryptoError::MalformedEncoding("token header too short"));
        }
        let client_id = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let session_id = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
        let name_len = usize::from(u16::from_le_bytes([bytes[12], bytes[13]]));
        if name_len > 64 {
            return Err(CryptoError::MalformedEncoding(
                "token player_name > 64 bytes",
            ));
        }
        let total = 14 + name_len + 8 + 8 + 1 + 16 + 32;
        if bytes.len() < total {
            return Err(CryptoError::MalformedEncoding("truncated token body"));
        }
        let player_name = std::str::from_utf8(&bytes[14..14 + name_len])
            .map_err(|_| CryptoError::MalformedEncoding("invalid utf-8 in token name"))?
            .to_string();
        let mut off = 14 + name_len;
        let issued_unix_s = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off += 8;
        let expires_unix_s = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        off += 8;
        let role_flags = bytes[off];
        off += 1;
        let mut nonce = [0u8; 16];
        nonce.copy_from_slice(&bytes[off..off + 16]);
        off += 16;
        let mut mac = [0u8; 32];
        mac.copy_from_slice(&bytes[off..off + 32]);
        Ok((
            Self {
                client_id,
                session_id,
                player_name,
                issued_unix_s,
                expires_unix_s,
                role_flags,
                nonce,
                mac,
            },
            total,
        ))
    }
}

/// Compute a 32-byte SHA-256 handshake transcript digest over ordered byte slices.
pub fn sha256_transcript(parts: &[&[u8]]) -> [u8; 32] {
    use sha2::Digest;
    let mut h = Sha256::new();
    h.update(b"aether-etas-v12-transcript");
    for part in parts {
        h.update((part.len() as u32).to_le_bytes());
        h.update(part);
    }
    let out = h.finalize();
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&out);
    digest
}

// ============================================================================
// Directional SessionCipher with 64-Packet Anti-Replay Window
// ============================================================================

/// Per-session directional ChaCha20-Poly1305 AEAD cipher with 64-packet anti-replay filter.
/// Intentionally non-`Clone` so sending nonces can never be duplicated across copies.
pub struct SessionCipher {
    session_id: u64,
    send_dir: u8,
    recv_dir: u8,
    send_key: SessionSecret,
    recv_key: SessionSecret,
    next_send_nonce: u64,
    highest_recv_nonce: u64,
    recv_window_bits: u64,
}

impl fmt::Debug for SessionCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionCipher")
            .field("session_id", &self.session_id)
            .field("next_send_nonce", &self.next_send_nonce)
            .field("highest_recv_nonce", &self.highest_recv_nonce)
            .finish()
    }
}

impl SessionCipher {
    /// Derive directional `c2s` and `s2c` keys from ephemeral-ephemeral X25519 (`dh_ee`),
    /// ephemeral-static server-identity X25519 (`dh_es`), server static public key, and room
    /// session key (all-zero in pure public-matchmaking mode).
    #[allow(clippy::too_many_arguments)]
    pub fn derive(
        is_client: bool,
        session_key: &[u8; 32],
        dh_ee: &[u8; 32],
        dh_es: &[u8; 32],
        server_static_pub: &[u8; 32],
        client_nonce: &[u8; 32],
        server_nonce: &[u8; 32],
        session_id: u64,
        transcript_hash: &[u8; 32],
    ) -> Self {
        let mut salt = [0u8; 96];
        salt[..32].copy_from_slice(client_nonce);
        salt[32..64].copy_from_slice(server_nonce);
        salt[64..96].copy_from_slice(server_static_pub);

        let mut ikm = [0u8; 96];
        ikm[..32].copy_from_slice(dh_ee);
        ikm[32..64].copy_from_slice(dh_es);
        ikm[64..96].copy_from_slice(session_key);

        let prk = hkdf_sha256_extract(&salt, &ikm);
        ikm.zeroize();

        let mut info = Vec::with_capacity(64);
        info.extend_from_slice(b"aether-etas-v12-keys");
        info.extend_from_slice(&session_id.to_le_bytes());
        info.extend_from_slice(transcript_hash);

        let mut okm = hkdf_sha256_expand(&prk, &info, 64);
        let mut c2s = [0u8; 32];
        let mut s2c = [0u8; 32];
        c2s.copy_from_slice(&okm[..32]);
        s2c.copy_from_slice(&okm[32..64]);
        okm.zeroize();

        let (send_key, recv_key, send_dir, recv_dir) = if is_client {
            (
                SessionSecret::from_bytes(c2s),
                SessionSecret::from_bytes(s2c),
                1u8,
                2u8,
            )
        } else {
            (
                SessionSecret::from_bytes(s2c),
                SessionSecret::from_bytes(c2s),
                2u8,
                1u8,
            )
        };

        Self {
            session_id,
            send_dir,
            recv_dir,
            send_key,
            recv_key,
            next_send_nonce: 1,
            highest_recv_nonce: 0,
            recv_window_bits: 0,
        }
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    fn build_nonce(dir: u8, counter: u64) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[0] = dir;
        nonce[4..12].copy_from_slice(&counter.to_le_bytes());
        nonce
    }

    fn build_aad(&self, protocol_version: u32, dir: u8, counter: u64) -> [u8; 21] {
        let mut aad = [0u8; 21];
        aad[0..4].copy_from_slice(&protocol_version.to_le_bytes());
        aad[4..12].copy_from_slice(&self.session_id.to_le_bytes());
        aad[12] = dir;
        aad[13..21].copy_from_slice(&counter.to_le_bytes());
        aad
    }

    /// Encrypt and authenticate `plaintext`. Returns `(packet_nonce, ciphertext_and_tag)`.
    pub fn seal_packet(
        &mut self,
        protocol_version: u32,
        plaintext: &[u8],
    ) -> Result<(u64, Vec<u8>), CryptoError> {
        if self.next_send_nonce == u64::MAX {
            return Err(CryptoError::NonceExhausted);
        }
        let counter = self.next_send_nonce;
        self.next_send_nonce += 1;
        let nonce = Self::build_nonce(self.send_dir, counter);
        let aad = self.build_aad(protocol_version, self.send_dir, counter);
        let sealed = aead_seal(self.send_key.as_bytes(), &nonce, &aad, plaintext);
        Ok((counter, sealed))
    }

    fn check_replay_window(&self, packet_nonce: u64) -> Result<(), CryptoError> {
        if packet_nonce == 0 {
            return Err(CryptoError::ReplayDetected);
        }
        if packet_nonce > self.highest_recv_nonce {
            return Ok(());
        }
        let diff = self.highest_recv_nonce - packet_nonce;
        if diff >= 64 {
            return Err(CryptoError::ReplayDetected);
        }
        if (self.recv_window_bits & (1u64 << diff)) != 0 {
            return Err(CryptoError::ReplayDetected);
        }
        Ok(())
    }

    fn record_replay_window(&mut self, packet_nonce: u64) {
        if packet_nonce > self.highest_recv_nonce {
            let shift = packet_nonce - self.highest_recv_nonce;
            if shift >= 64 {
                self.recv_window_bits = 1;
            } else {
                self.recv_window_bits = (self.recv_window_bits << shift) | 1;
            }
            self.highest_recv_nonce = packet_nonce;
        } else {
            let diff = self.highest_recv_nonce - packet_nonce;
            if diff < 64 {
                self.recv_window_bits |= 1u64 << diff;
            }
        }
    }

    /// Decrypt and authenticate `ciphertext_and_tag`, rejecting replayed or ancient nonces.
    /// The anti-replay window is updated ONLY after AEAD authentication succeeds.
    pub fn open_packet(
        &mut self,
        protocol_version: u32,
        packet_nonce: u64,
        ciphertext_and_tag: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        self.check_replay_window(packet_nonce)?;
        let nonce = Self::build_nonce(self.recv_dir, packet_nonce);
        let aad = self.build_aad(protocol_version, self.recv_dir, packet_nonce);
        let plaintext = aead_open(self.recv_key.as_bytes(), &nonce, &aad, ciphertext_and_tag)?;
        self.record_replay_window(packet_nonce);
        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        let clean: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(clean.len() % 2, 0);
        (0..clean.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn rfc8439_chacha20_poly1305_test_vector() {
        // RFC 8439 Section 2.8.2 test vector verified against RustCrypto `chacha20poly1305`.
        let key: [u8; 32] = hex_to_bytes(
            "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f",
        )
        .try_into()
        .unwrap();
        let nonce: [u8; 12] = hex_to_bytes("070000004041424344454647")
            .try_into()
            .unwrap();
        let aad = hex_to_bytes("50515253c0c1c2c3c4c5c6c7");
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

        let expected_ct = hex_to_bytes(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6\
             3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36\
             92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc\
             3ff4def08e4b7a9de576d26586cec64b6116",
        );
        let expected_tag = hex_to_bytes("1ae10b594f09e26a7e902ecbd0600691");

        let sealed = aead_seal(&key, &nonce, &aad, plaintext);
        assert_eq!(&sealed[..expected_ct.len()], expected_ct.as_slice());
        assert_eq!(&sealed[expected_ct.len()..], expected_tag.as_slice());

        let opened = aead_open(&key, &nonce, &aad, &sealed).expect("valid AEAD open");
        assert_eq!(opened.as_slice(), plaintext);

        let mut bad_ct = sealed.clone();
        bad_ct[0] ^= 0x01;
        assert_eq!(
            aead_open(&key, &nonce, &aad, &bad_ct),
            Err(CryptoError::AuthFailed)
        );

        let mut bad_tag = sealed.clone();
        let last = bad_tag.len() - 1;
        bad_tag[last] ^= 0x80;
        assert_eq!(
            aead_open(&key, &nonce, &aad, &bad_tag),
            Err(CryptoError::AuthFailed)
        );

        let mut bad_aad = aad.clone();
        bad_aad[0] ^= 0x01;
        assert_eq!(
            aead_open(&key, &nonce, &bad_aad, &sealed),
            Err(CryptoError::AuthFailed)
        );
    }

    #[test]
    fn rfc5869_hkdf_sha256_test_vector() {
        // RFC 5869 Appendix A.1 Test Case 1 verified against RustCrypto `hkdf` + `sha2`.
        let ikm = hex_to_bytes("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
        let salt = hex_to_bytes("000102030405060708090a0b0c");
        let info = hex_to_bytes("f0f1f2f3f4f5f6f7f8f9");
        let expected_prk = hex_to_bytes(
            "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5",
        );
        let expected_okm = hex_to_bytes(
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf\
             34007208d5b887185865",
        );

        let prk = hkdf_sha256_extract(&salt, &ikm);
        assert_eq!(prk.as_slice(), expected_prk.as_slice());
        let okm = hkdf_sha256_expand(&prk, &info, 42);
        assert_eq!(okm.as_slice(), expected_okm.as_slice());
    }

    #[test]
    fn rfc7748_x25519_test_vector() {
        // RFC 7748 Section 6.1 Alice/Bob DH test vector verified against `x25519-dalek`.
        let alice_priv: [u8; 32] = hex_to_bytes(
            "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
        )
        .try_into()
        .unwrap();
        let alice_pub_expected: [u8; 32] = hex_to_bytes(
            "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a",
        )
        .try_into()
        .unwrap();
        let bob_priv: [u8; 32] = hex_to_bytes(
            "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb",
        )
        .try_into()
        .unwrap();
        let bob_pub_expected: [u8; 32] = hex_to_bytes(
            "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f",
        )
        .try_into()
        .unwrap();
        let shared_expected: [u8; 32] = hex_to_bytes(
            "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742",
        )
        .try_into()
        .unwrap();

        let alice_pub = x25519_public_key(&alice_priv);
        let bob_pub = x25519_public_key(&bob_priv);
        assert_eq!(alice_pub, alice_pub_expected);
        assert_eq!(bob_pub, bob_pub_expected);

        let shared_a = x25519_diffie_hellman(&alice_priv, &bob_pub).expect("alice dh");
        let shared_b = x25519_diffie_hellman(&bob_priv, &alice_pub).expect("bob dh");
        assert_eq!(shared_a, shared_expected);
        assert_eq!(shared_b, shared_expected);

        assert_eq!(
            x25519_diffie_hellman(&alice_priv, &[0u8; 32]),
            Err(CryptoError::LowOrderPoint)
        );
    }

    #[test]
    fn tampered_and_replayed_session_packets_are_rejected() {
        let sk = random_bytes_32();
        let server_id = ServerIdentityKey::generate();
        let a_priv = random_bytes_32();
        let b_priv = random_bytes_32();
        let dh_ee = x25519_diffie_hellman(&a_priv, &x25519_public_key(&b_priv)).unwrap();
        let dh_es_c = x25519_diffie_hellman(&a_priv, &server_id.public_key()).unwrap();
        let dh_es_s = server_id.dh(&x25519_public_key(&a_priv)).unwrap();
        assert_eq!(dh_es_c, dh_es_s);
        let cn = random_bytes_32();
        let sn = random_bytes_32();
        let transcript = sha256_transcript(&[b"hello-wire", b"challenge-wire"]);
        let mut bad_transcript = transcript;
        bad_transcript[0] ^= 0x01;
        let mut client = SessionCipher::derive(
            true,
            &sk,
            &dh_ee,
            &dh_es_c,
            &server_id.public_key(),
            &cn,
            &sn,
            42,
            &transcript,
        );
        let mut server = SessionCipher::derive(
            false,
            &sk,
            &dh_ee,
            &dh_es_s,
            &server_id.public_key(),
            &cn,
            &sn,
            42,
            &transcript,
        );
        let mut wrong_transcript_srv = SessionCipher::derive(
            false,
            &sk,
            &dh_ee,
            &dh_es_s,
            &server_id.public_key(),
            &cn,
            &sn,
            42,
            &bad_transcript,
        );

        // MITM holding shared session_key but lacking server_id.private derives different keys.
        let mitm_id = ServerIdentityKey::generate();
        let dh_es_mitm = mitm_id.dh(&x25519_public_key(&a_priv)).unwrap();
        let mut mitm = SessionCipher::derive(
            false,
            &sk,
            &dh_ee,
            &dh_es_mitm,
            &server_id.public_key(),
            &cn,
            &sn,
            42,
            &transcript,
        );

        let (n1, ct1) = client.seal_packet(12, b"pkt-1").unwrap();
        let (n2, ct2) = client.seal_packet(12, b"pkt-2").unwrap();
        let (n3, ct3) = client.seal_packet(12, b"pkt-3").unwrap();

        assert_eq!(mitm.open_packet(12, n1, &ct1), Err(CryptoError::AuthFailed));
        assert_eq!(
            wrong_transcript_srv.open_packet(12, n1, &ct1),
            Err(CryptoError::AuthFailed)
        );

        // 1-bit tamper in ciphertext rejected.
        let mut bad_ct = ct1.clone();
        bad_ct[0] ^= 0x01;
        assert_eq!(server.open_packet(12, n1, &bad_ct), Err(CryptoError::AuthFailed));

        // 1-bit tamper in Poly1305 tag rejected.
        let mut bad_tag = ct1.clone();
        let last = bad_tag.len() - 1;
        bad_tag[last] ^= 0x40;
        assert_eq!(server.open_packet(12, n1, &bad_tag), Err(CryptoError::AuthFailed));

        // Wrong protocol version (AAD mismatch) rejected.
        assert_eq!(server.open_packet(11, n1, &ct1), Err(CryptoError::AuthFailed));

        // Wrong nonce (AAD + nonce mismatch) rejected without poisoning replay window.
        assert_eq!(server.open_packet(12, 999, &ct1), Err(CryptoError::AuthFailed));

        // Genuine out-of-order packets within 64-packet window still succeed.
        assert_eq!(server.open_packet(12, n3, &ct3).unwrap(), b"pkt-3");
        assert_eq!(server.open_packet(12, n1, &ct1).unwrap(), b"pkt-1");

        // Exact replay of accepted packet rejected.
        assert_eq!(
            server.open_packet(12, n1, &ct1),
            Err(CryptoError::ReplayDetected)
        );
        assert_eq!(server.open_packet(12, n2, &ct2).unwrap(), b"pkt-2");

        // Advance beyond 64-packet window and verify stale nonce is rejected.
        for _ in 0..70 {
            let (n, ct) = client.seal_packet(12, b"advance").unwrap();
            server.open_packet(12, n, &ct).unwrap();
        }
        assert_eq!(
            server.open_packet(12, n1, &ct1),
            Err(CryptoError::ReplayDetected)
        );
    }

    #[test]
    fn session_token_mint_verify_expire_session_bind_and_utf8_truncation() {
        let server_token_secret = random_bytes_32();
        let shared_session_key = random_bytes_32();
        let tok = SessionToken::mint(
            &server_token_secret,
            7,
            9001,
            "PlayerSeven",
            1_000,
            300,
            TOKEN_ROLE_PRIVILEGED,
        );
        assert!(tok.is_privileged());
        tok.verify(&server_token_secret, Some(9001), 1_100)
            .expect("valid token");
        assert_eq!(
            tok.verify(&server_token_secret, Some(9002), 1_100),
            Err(CryptoError::InvalidToken)
        );
        assert_eq!(
            tok.verify(&server_token_secret, Some(9001), 1_301),
            Err(CryptoError::TokenExpired)
        );
        assert_eq!(
            tok.verify(&shared_session_key, Some(9001), 1_100),
            Err(CryptoError::InvalidToken)
        );

        let encoded = tok.encode();
        let (decoded, used) = SessionToken::decode(&encoded).expect("decode token");
        assert_eq!(used, encoded.len());
        assert!(decoded.ct_eq(&tok));

        let mut tampered = decoded;
        tampered.role_flags = 0;
        assert_eq!(
            tampered.verify(&server_token_secret, Some(9001), 1_100),
            Err(CryptoError::InvalidToken)
        );

        // Multi-byte UTF-8 name > 64 bytes truncates on char boundary BEFORE MAC computation.
        let long_utf8 = "🔥".repeat(25); // 100 bytes (4 bytes each)
        let utf8_tok = SessionToken::mint(&server_token_secret, 9, 42, long_utf8, 1_000, 300, 0);
        assert!(utf8_tok.player_name.len() <= 64);
        assert_eq!(utf8_tok.player_name.len(), 64);
        let enc = utf8_tok.encode();
        let (dec, _) = SessionToken::decode(&enc).expect("utf8 token decode");
        dec.verify(&server_token_secret, Some(42), 1_100)
            .expect("utf8 token MAC verifies after roundtrip");
    }
}
