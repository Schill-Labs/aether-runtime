//! Pure-Rust RFC 6455 WebSocket handshake, SHA-1, and binary/control frame codec for `/ws/viewport`.

use std::io::{self, Read, Write};

pub const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
pub const MAX_CLIENT_WS_PAYLOAD: usize = 4 * 1024 * 1024;

pub const OPCODE_CONTINUATION: u8 = 0x0;
pub const OPCODE_TEXT: u8 = 0x1;
pub const OPCODE_BINARY: u8 = 0x2;
pub const OPCODE_CLOSE: u8 = 0x8;
pub const OPCODE_PING: u8 = 0x9;
pub const OPCODE_PONG: u8 = 0xA;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsFrame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// Pure-Rust FIPS 180-4 SHA-1 digest (20 bytes) used for RFC 6455 `Sec-WebSocket-Accept`.
pub fn sha1_digest(input: &[u8]) -> [u8; 20] {
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// Compute `Sec-WebSocket-Accept` = base64(SHA1(trim(key) + WS_GUID)).
pub fn compute_websocket_accept(client_key: &str) -> String {
    let combined = format!("{}{}", client_key.trim(), WS_GUID);
    let digest = sha1_digest(combined.as_bytes());
    crate::ai_hub::b64_encode(&digest)
}

/// Validate RFC 6455 client upgrade headers and return the `Sec-WebSocket-Key`.
pub fn validate_upgrade_headers(headers: &[(String, String)]) -> Result<String, &'static str> {
    let mut upgrade_ws = false;
    let mut conn_upgrade = false;
    let mut version_13 = false;
    let mut ws_key: Option<String> = None;

    for (name, value) in headers {
        let k = name.trim().to_ascii_lowercase();
        let v = value.trim();
        match k.as_str() {
            "upgrade" => {
                if v.split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("websocket"))
                {
                    upgrade_ws = true;
                }
            }
            "connection" => {
                if v.split(',')
                    .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
                {
                    conn_upgrade = true;
                }
            }
            "sec-websocket-version" => {
                if v == "13" {
                    version_13 = true;
                }
            }
            "sec-websocket-key" if !v.is_empty() => {
                ws_key = Some(v.to_string());
            }
            _ => {}
        }
    }

    if !upgrade_ws {
        return Err("missing Upgrade: websocket header");
    }
    if !conn_upgrade {
        return Err("missing Connection: Upgrade header");
    }
    if !version_13 {
        return Err("missing or unsupported Sec-WebSocket-Version (expected 13)");
    }
    ws_key.ok_or("missing Sec-WebSocket-Key header")
}

/// Format an HTTP/1.1 `101 Switching Protocols` response for a valid `Sec-WebSocket-Key`.
pub fn build_handshake_response(client_key: &str) -> String {
    let accept = compute_websocket_accept(client_key);
    format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\
         Cache-Control: no-store\r\n\r\n"
    )
}

/// Encode an unmasked server-to-client RFC 6455 frame.
pub fn encode_server_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let header_len = if len < 126 {
        2
    } else if len <= u16::MAX as usize {
        4
    } else {
        10
    };
    let mut out = Vec::with_capacity(header_len + len);
    out.push(0x80 | (opcode & 0x0F));
    if len < 126 {
        out.push(len as u8);
    } else if len <= u16::MAX as usize {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

pub fn write_ws_frame(stream: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let frame = encode_server_frame(opcode, payload);
    stream.write_all(&frame)?;
    stream.flush()
}

pub fn encode_close_payload(code: u16, reason: &str) -> Vec<u8> {
    let mut end = reason.len().min(123);
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = Vec::with_capacity(2 + end);
    out.extend_from_slice(&code.to_be_bytes());
    out.extend_from_slice(&reason.as_bytes()[..end]);
    out
}

/// Read a single RFC 6455 frame from `reader`.
///
/// Returns `Ok(None)` on clean EOF before the header begins, propagates `WouldBlock`/`TimedOut`
/// on the first header byte so callers can poll without blocking streaming, and rejects oversized
/// payloads cleanly with `ErrorKind::InvalidData`.
pub fn read_ws_frame(reader: &mut impl Read, max_payload_bytes: usize) -> io::Result<Option<WsFrame>> {
    let mut head = [0u8; 2];
    match reader.read_exact(&mut head[..1]) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    reader.read_exact(&mut head[1..2])?;

    let fin = (head[0] & 0x80) != 0;
    let opcode = head[0] & 0x0F;
    let masked = (head[1] & 0x80) != 0;
    let len7 = head[1] & 0x7F;
    let is_control = (opcode & 0x08) != 0;

    if is_control && !fin {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("RFC 6455 §5.5 violation: fragmented control frame opcode 0x{opcode:X}"),
        ));
    }
    if is_control && len7 > 125 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("RFC 6455 §5.5 violation: control frame opcode 0x{opcode:X} payload exceeds 125 bytes (len7={len7})"),
        ));
    }

    let payload_len: usize = match len7 {
        0..=125 => len7 as usize,
        126 => {
            let mut ext = [0u8; 2];
            reader.read_exact(&mut ext)?;
            u16::from_be_bytes(ext) as usize
        }
        _ => {
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext)?;
            let raw = u64::from_be_bytes(ext);
            if raw > max_payload_bytes as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("websocket payload {raw} bytes exceeds limit {max_payload_bytes}"),
                ));
            }
            raw as usize
        }
    };

    if payload_len > max_payload_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("websocket payload {payload_len} bytes exceeds limit {max_payload_bytes}"),
        ));
    }

    let mut mask = [0u8; 4];
    if masked {
        reader.read_exact(&mut mask)?;
    }

    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload)?;
        if masked {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
    }

    Ok(Some(WsFrame {
        fin,
        opcode,
        payload,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode_masked_client_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
        let len = payload.len();
        let mut out = Vec::new();
        out.push(0x80 | (opcode & 0x0F));
        if len < 126 {
            out.push(0x80 | (len as u8));
        } else if len <= u16::MAX as usize {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            out.push(0x80 | 127);
            out.extend_from_slice(&(len as u64).to_be_bytes());
        }
        out.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            out.push(b ^ mask[i % 4]);
        }
        out
    }

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        // RFC 6455 Section 1.3 canonical test vector
        let accept = compute_websocket_accept("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn upgrade_header_validation_handles_valid_and_invalid_cases() {
        let valid = vec![
            ("Host".into(), "127.0.0.1:8080".into()),
            ("Upgrade".into(), "WebSocket".into()),
            ("Connection".into(), "keep-alive, Upgrade".into()),
            ("Sec-WebSocket-Key".into(), "dGhlIHNhbXBsZSBub25jZQ==".into()),
            ("Sec-WebSocket-Version".into(), "13".into()),
        ];
        assert_eq!(
            validate_upgrade_headers(&valid).unwrap(),
            "dGhlIHNhbXBsZSBub25jZQ=="
        );

        let missing_upgrade = vec![
            ("Connection".into(), "Upgrade".into()),
            ("Sec-WebSocket-Key".into(), "abc".into()),
            ("Sec-WebSocket-Version".into(), "13".into()),
        ];
        assert!(validate_upgrade_headers(&missing_upgrade).is_err());

        let wrong_version = vec![
            ("Upgrade".into(), "websocket".into()),
            ("Connection".into(), "Upgrade".into()),
            ("Sec-WebSocket-Key".into(), "abc".into()),
            ("Sec-WebSocket-Version".into(), "8".into()),
        ];
        assert!(validate_upgrade_headers(&wrong_version).is_err());
    }

    #[test]
    fn frame_roundtrip_small_medium_and_large_payloads() {
        for size in [64usize, 10 * 1024, 70 * 1024] {
            let payload: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(31) & 0xFF) as u8).collect();

            // Server frame (unmasked)
            let wire_srv = encode_server_frame(OPCODE_BINARY, &payload);
            let mut cur_srv = Cursor::new(wire_srv);
            let decoded_srv = read_ws_frame(&mut cur_srv, MAX_CLIENT_WS_PAYLOAD)
                .unwrap()
                .unwrap();
            assert!(decoded_srv.fin);
            assert_eq!(decoded_srv.opcode, OPCODE_BINARY);
            assert_eq!(decoded_srv.payload, payload);

            // Client frame (masked)
            let wire_cli = encode_masked_client_frame(OPCODE_BINARY, &payload, [0x12, 0x34, 0x56, 0x78]);
            let mut cur_cli = Cursor::new(wire_cli);
            let decoded_cli = read_ws_frame(&mut cur_cli, MAX_CLIENT_WS_PAYLOAD)
                .unwrap()
                .unwrap();
            assert_eq!(decoded_cli.opcode, OPCODE_BINARY);
            assert_eq!(decoded_cli.payload, payload);
        }
    }

    #[test]
    fn ping_pong_and_close_frame_roundtrip() {
        let ping_wire = encode_masked_client_frame(OPCODE_PING, b"hb", [0xAA, 0xBB, 0xCC, 0xDD]);
        let ping = read_ws_frame(&mut Cursor::new(ping_wire), MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
        assert_eq!(ping.opcode, OPCODE_PING);
        assert_eq!(ping.payload, b"hb");

        let pong_wire = encode_server_frame(OPCODE_PONG, &ping.payload);
        let pong = read_ws_frame(&mut Cursor::new(pong_wire), MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
        assert_eq!(pong.opcode, OPCODE_PONG);
        assert_eq!(pong.payload, b"hb");

        let close_payload = encode_close_payload(1000, "normal_closure");
        let close_wire = encode_server_frame(OPCODE_CLOSE, &close_payload);
        let close = read_ws_frame(&mut Cursor::new(close_wire), MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
        assert_eq!(close.opcode, OPCODE_CLOSE);
        assert_eq!(u16::from_be_bytes([close.payload[0], close.payload[1]]), 1000);
        assert_eq!(&close.payload[2..], b"normal_closure");
    }

    #[test]
    fn malformed_and_oversized_frames_fail_safely_without_panic() {
        // Truncated header / payload -> UnexpectedEof
        let truncated = vec![0x82u8, 0x7Eu8, 0x01u8];
        assert!(read_ws_frame(&mut Cursor::new(truncated), MAX_CLIENT_WS_PAYLOAD).is_err());

        // Oversized 64-bit length -> InvalidData without allocating gigabytes
        let mut oversized = vec![0x82u8, 0x7Fu8];
        oversized.extend_from_slice(&(128u64 * 1024 * 1024).to_be_bytes());
        let err = read_ws_frame(&mut Cursor::new(oversized), MAX_CLIENT_WS_PAYLOAD).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        // Clean empty EOF -> Ok(None)
        assert!(read_ws_frame(&mut Cursor::new(Vec::<u8>::new()), MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .is_none());
    }

    #[test]
    fn close_payload_clamps_multibyte_utf8_on_char_boundary() {
        // 4-byte emoji repeated 40 times = 160 bytes; byte 123 falls inside codepoint 31.
        let emojis = "🚀".repeat(40);
        let payload = encode_close_payload(1000, &emojis);
        assert!(payload.len() <= 125);
        assert_eq!(payload.len(), 2 + 120);
        assert_eq!(std::str::from_utf8(&payload[2..]).unwrap(), &"🚀".repeat(30));

        // Prefix of 121 ASCII 'a' + 3-byte '中' (124 bytes total): must clamp to 121 bytes.
        let mixed = format!("{}中tail", "a".repeat(121));
        let payload2 = encode_close_payload(1001, &mixed);
        assert_eq!(payload2.len(), 2 + 121);
        assert_eq!(std::str::from_utf8(&payload2[2..]).unwrap(), &"a".repeat(121));
    }

    #[test]
    fn control_frames_enforce_rfc6455_fin_and_max_125_bytes_t5() {
        // 130-byte masked PING must be rejected with InvalidData
        let big_ping = encode_masked_client_frame(OPCODE_PING, &[b'x'; 130], [1, 2, 3, 4]);
        let err = read_ws_frame(&mut Cursor::new(big_ping), MAX_CLIENT_WS_PAYLOAD).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        // 126-byte CLOSE must be rejected with InvalidData
        let big_close = encode_masked_client_frame(OPCODE_CLOSE, &[b'c'; 126], [5, 6, 7, 8]);
        let err_close = read_ws_frame(&mut Cursor::new(big_close), MAX_CLIENT_WS_PAYLOAD).unwrap_err();
        assert_eq!(err_close.kind(), io::ErrorKind::InvalidData);

        // Fragmented PING (fin = 0) must be rejected with InvalidData
        let mut frag_ping = encode_masked_client_frame(OPCODE_PING, b"hi", [9, 10, 11, 12]);
        frag_ping[0] &= 0x7F;
        let err_frag = read_ws_frame(&mut Cursor::new(frag_ping), MAX_CLIENT_WS_PAYLOAD).unwrap_err();
        assert_eq!(err_frag.kind(), io::ErrorKind::InvalidData);

        // Exactly 125-byte masked PING with fin=1 is valid per RFC 6455 §5.5
        let ok_ping = encode_masked_client_frame(OPCODE_PING, &[b'p'; 125], [1, 2, 3, 4]);
        let parsed = read_ws_frame(&mut Cursor::new(ok_ping), MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
        assert!(parsed.fin);
        assert_eq!(parsed.opcode, OPCODE_PING);
        assert_eq!(parsed.payload.len(), 125);
    }
}
