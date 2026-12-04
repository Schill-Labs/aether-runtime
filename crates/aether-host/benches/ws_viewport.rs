//! Reproducible P17 benchmark: RFC 6455 handshake + loopback TCP WebSocket binary viewport
//! frame encode/send/recv/decode latency (`p50_ms`, `p95_ms < 16.0`, `fps`, JSON stdout).

use aether_host::ws_viewport::{
    build_handshake_response, compute_websocket_accept, read_ws_frame, validate_upgrade_headers,
    write_ws_frame, MAX_CLIENT_WS_PAYLOAD, OPCODE_BINARY,
};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let frame_count = 60usize;
    let payload_bytes = 16 * 1024usize;
    let payload: Vec<u8> = (0..payload_bytes)
        .map(|i| ((i.wrapping_mul(37)) ^ (i >> 3)) as u8)
        .collect();
    let expected_payload = payload.clone();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback ws bench listener");
    let addr = listener.local_addr().expect("local_addr");

    let server_handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept client");
        stream.set_nodelay(true).expect("nodelay");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));

        let mut req_line = String::new();
        reader.read_line(&mut req_line).expect("read request line");
        assert!(req_line.starts_with("GET /ws/viewport "), "bad req: {req_line}");

        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read header");
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        let key = validate_upgrade_headers(&headers).expect("valid ws upgrade headers");
        let resp = build_handshake_response(&key);
        stream.write_all(resp.as_bytes()).expect("write 101");
        stream.flush().expect("flush 101");

        // Echo/push binary frames stamped with sequence id on demand
        for seq in 0..frame_count {
            let mut ack = [0u8; 4];
            use std::io::Read as _;
            reader.read_exact(&mut ack).expect("read client frame trigger");
            let mut frame = payload.clone();
            frame[0..4].copy_from_slice(&(seq as u32).to_le_bytes());
            write_ws_frame(&mut stream, OPCODE_BINARY, &frame).expect("write binary ws frame");
        }
    });

    let mut client = TcpStream::connect(addr).expect("connect ws loopback");
    client.set_nodelay(true).expect("client nodelay");
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");

    let ws_key = "dGhlIHNhbXBsZSBub25jZQ==";
    let handshake_t0 = Instant::now();
    let req = format!(
        "GET /ws/viewport HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {ws_key}\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    client.write_all(req.as_bytes()).expect("write upgrade");
    client.flush().expect("flush upgrade");

    let mut reader = BufReader::new(client.try_clone().expect("clone client"));
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("read 101 status");
    assert!(status_line.contains("101"), "expected 101, got {status_line}");
    let expected_accept = compute_websocket_accept(ws_key);
    let mut saw_accept = false;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read 101 header");
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.trim().eq_ignore_ascii_case("sec-websocket-accept")
                && v.trim() == expected_accept
            {
                saw_accept = true;
            }
        }
    }
    assert!(saw_accept, "missing valid Sec-WebSocket-Accept");
    let handshake_ms = handshake_t0.elapsed().as_secs_f64() * 1000.0;

    let mut latencies_ms = Vec::with_capacity(frame_count);
    for seq in 0..frame_count {
        let t0 = Instant::now();
        client
            .write_all(&(seq as u32).to_le_bytes())
            .expect("trigger frame");
        client.flush().expect("flush trigger");
        let frame = read_ws_frame(&mut reader, MAX_CLIENT_WS_PAYLOAD)
            .expect("read ws frame")
            .expect("non-eof ws frame");
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(frame.opcode, OPCODE_BINARY);
        assert_eq!(frame.payload.len(), payload_bytes);
        assert_eq!(&frame.payload[0..4], &(seq as u32).to_le_bytes());
        assert_eq!(&frame.payload[4..], &expected_payload[4..]);
        latencies_ms.push(dt_ms);
    }

    server_handle.join().expect("server thread");

    latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = latencies_ms[latencies_ms.len() / 2];
    let p95_idx = ((latencies_ms.len() as f64) * 0.95).ceil() as usize;
    let p95_ms = latencies_ms[p95_idx.min(latencies_ms.len() - 1)];
    let mean_ms = latencies_ms.iter().sum::<f64>() / latencies_ms.len() as f64;
    let fps = 1000.0 / mean_ms.max(1e-4);
    let pass = p95_ms < 16.0 && fps >= 60.0;

    println!(
        "{{\"bench\":\"ws_viewport\",\"frames\":{},\"payload_bytes\":{},\"handshake_ms\":{:.3},\"p50_ms\":{:.4},\"p95_ms\":{:.4},\"mean_ms\":{:.4},\"fps\":{:.1},\"pass\":{}}}",
        frame_count,
        payload_bytes,
        handshake_ms,
        p50_ms,
        p95_ms,
        mean_ms,
        fps,
        pass
    );

    if !pass {
        std::process::exit(1);
    }
}
