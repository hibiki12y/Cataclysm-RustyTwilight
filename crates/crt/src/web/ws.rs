//! Pure-Rust RFC 6455 WebSocket handshake (SHA-1 + Base64) and frame codec.

#[cfg(test)]
use std::io::Write;
use std::{
    io::{self, Read},
    net::SocketAddr,
    time::{Duration, Instant},
};

use super::http::{self, Request};

/// Maximum incoming WebSocket message size (64 KiB).
pub(crate) const MAX_PAYLOAD: usize = 64 * 1024;
/// Maximum number of fragments permitted for a single fragmented text message.
pub(crate) const MAX_FRAGMENTS: usize = 64;
/// Default wall-clock budget for completing an in-progress frame or fragmented
/// message once its first byte has arrived.
pub(crate) const WS_MESSAGE_DEADLINE: Duration = Duration::from_secs(15);
/// RFC 6455 WebSocket GUID appended to `Sec-WebSocket-Key`.
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Base64 encoding alphabet.
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// In-progress fragmented text message tracked across interleaved control frames.
#[derive(Debug)]
pub(crate) struct PendingText {
    buf: Vec<u8>,
    fragments: usize,
    started: Instant,
}

/// Decoded WebSocket frame from a client.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    Text(String),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

/// Errors produced when decoding an incoming client frame.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// Clean EOF at a frame boundary.
    Eof,
    /// Incoming frame or fragmented message exceeded `MAX_PAYLOAD` or `MAX_FRAGMENTS`.
    TooLarge,
    /// Malformed frame, unmasked client frame, or invalid opcode/close payload.
    Protocol,
    /// Unsupported data opcode (RFC 6455 close code 1003, e.g. binary frame).
    Unsupported,
    /// Invalid UTF-8 in a text or close-reason frame.
    InvalidUtf8,
    /// Underlying read error or mid-frame/fragment deadline expiry.
    Io,
}

/// Computes SHA-1 digest (FIPS 180-4) purely in safe Rust.
pub(crate) fn sha1(input: &[u8]) -> [u8; 20] {
    let mut msg = Vec::with_capacity(input.len() + 72);
    msg.extend_from_slice(input);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xefcd_ab89;
    let mut h2: u32 = 0x98ba_dcfe;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xc3d2_e1f0;

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdcu32),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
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
    for (dst, word) in out.chunks_exact_mut(4).zip([h0, h1, h2, h3, h4]) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Encodes raw bytes with standard Base64 and `=` padding.
pub(crate) fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Computes the `Sec-WebSocket-Accept` response header for a client key.
pub(crate) fn accept_key(client_key: &str) -> String {
    let mut combined = String::with_capacity(client_key.trim().len() + WS_GUID.len());
    combined.push_str(client_key.trim());
    combined.push_str(WS_GUID);
    base64_encode(&sha1(combined.as_bytes()))
}

fn strip_origin_scheme(origin: &str) -> Option<&str> {
    if !origin.is_ascii() {
        return None;
    }
    if let Some(prefix) = origin.get(..7) {
        if prefix.eq_ignore_ascii_case("http://") {
            return origin.get(7..);
        }
    }
    if let Some(prefix) = origin.get(..8) {
        if prefix.eq_ignore_ascii_case("https://") {
            return origin.get(8..);
        }
    }
    None
}

/// Validates RFC 6455 §4.1/§4.2.1 `Sec-WebSocket-Key`: a 16-byte nonce encoded
/// as 24 Base64 characters (`[A-Za-z0-9+/]{21}[AQgw]==`).
fn is_valid_ws_key(key: &str) -> bool {
    let b = key.as_bytes();
    if b.len() != 24 || b[22] != b'=' || b[23] != b'=' {
        return false;
    }
    let is_b64 = |c: u8| c.is_ascii_alphanumeric() || c == b'+' || c == b'/';
    b[..21].iter().copied().all(is_b64) && matches!(b[21], b'A' | b'Q' | b'g' | b'w')
}

fn origin_matches_host(
    origin: &str,
    host: &str,
    local_addr: SocketAddr,
    extra: &http::AllowedHosts,
) -> bool {
    let Some(authority) = strip_origin_scheme(origin) else {
        return false;
    };
    if authority.is_empty()
        || !authority.bytes().all(|b| b.is_ascii_graphic())
        || authority
            .bytes()
            .any(|b| matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@' | b','))
    {
        return false;
    }
    authority.eq_ignore_ascii_case(host.trim())
        && http::is_allowed_host_with_extra(authority, local_addr, extra)
}

/// Validates RFC 6455 HTTP upgrade headers, strict `Host` allowlist (including
/// optional `CRT_WEB_ALLOWED_HOSTS` entries), and mandatory same-origin `Origin`
/// header, returning the client key.
pub(crate) fn validate_upgrade_with_hosts(
    req: &Request,
    local_addr: SocketAddr,
    extra: &http::AllowedHosts,
) -> Result<String, (u16, &'static str)> {
    if req.method != "GET" {
        return Err((405, "Method Not Allowed"));
    }
    if req.version != "HTTP/1.1" {
        return Err((400, "Bad Request"));
    }
    let Some(host) = req.header("host").map(str::trim) else {
        return Err((400, "Bad Request"));
    };
    if !http::is_allowed_host_with_extra(host, local_addr, extra) {
        return Err((403, "Forbidden"));
    }
    if !req
        .header("upgrade")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("websocket"))
    {
        return Err((400, "Bad Request"));
    }
    if !req.header_has_token("connection", "upgrade") {
        return Err((400, "Bad Request"));
    }
    if req.header("sec-websocket-version").map(str::trim) != Some("13") {
        return Err((400, "Bad Request"));
    }
    let Some(key) = req.header("sec-websocket-key").map(str::trim) else {
        return Err((400, "Bad Request"));
    };
    if !is_valid_ws_key(key) {
        return Err((400, "Bad Request"));
    }
    let Some(origin) = req.header("origin").map(str::trim) else {
        return Err((403, "Forbidden"));
    };
    if !origin_matches_host(origin, host, local_addr, extra) {
        return Err((403, "Forbidden"));
    }
    Ok(key.to_owned())
}

/// Validates RFC 6455 HTTP upgrade headers, strict `Host` allowlist, and
/// mandatory same-origin `Origin` header, returning the client key.
#[cfg(test)]
pub(crate) fn validate_upgrade(
    req: &Request,
    local_addr: SocketAddr,
) -> Result<String, (u16, &'static str)> {
    validate_upgrade_with_hosts(req, local_addr, &http::AllowedHosts::default())
}

/// Encodes the HTTP 101 Switching Protocols handshake reply bytes.
pub(crate) fn encode_handshake(client_key: &str) -> Vec<u8> {
    let accept = accept_key(client_key);
    format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    )
    .into_bytes()
}

/// Writes the HTTP 101 Switching Protocols handshake reply.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn write_handshake(writer: &mut impl Write, client_key: &str) -> io::Result<()> {
    writer.write_all(&encode_handshake(client_key))?;
    writer.flush()
}

fn validate_close_payload(payload: &[u8]) -> Result<(), ReadError> {
    match payload.len() {
        0 => Ok(()),
        1 => Err(ReadError::Protocol),
        _ => {
            let code = u16::from_be_bytes([payload[0], payload[1]]);
            if !matches!(code, 1000..=1003 | 1007..=1011 | 3000..=4999) {
                return Err(ReadError::Protocol);
            }
            std::str::from_utf8(&payload[2..])
                .map(|_| ())
                .map_err(|_| ReadError::InvalidUtf8)
        }
    }
}

fn read_exact_buf(
    reader: &mut impl Read,
    buf: &mut [u8],
    allow_eof_at_zero: bool,
    deadline: &mut Option<Instant>,
    message_budget: Duration,
    should_stop: &impl Fn() -> bool,
) -> Result<(), ReadError> {
    let mut filled = 0;
    while filled < buf.len() {
        if should_stop() {
            return Err(ReadError::Eof);
        }
        match reader.read(&mut buf[filled..]) {
            Ok(0) if allow_eof_at_zero && filled == 0 => return Err(ReadError::Eof),
            Ok(0) => return Err(ReadError::Io),
            Ok(n) => {
                filled += n;
                if deadline.is_none() {
                    *deadline = Some(Instant::now() + message_budget);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if should_stop() {
                    return Err(ReadError::Eof);
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(ReadError::Io);
                }
                continue;
            }
            Err(_) => return Err(ReadError::Io),
        }
    }
    Ok(())
}

/// Reads one masked client frame (assembling fragmented text messages up to
/// `MAX_PAYLOAD` and `MAX_FRAGMENTS`). Control frames interleaved inside a
/// fragmented text message are returned directly.
#[cfg(test)]
pub(crate) fn read_frame(
    reader: &mut impl Read,
    pending_text: &mut Option<PendingText>,
) -> Result<Frame, ReadError> {
    read_frame_with(reader, pending_text, || false)
}

/// Like [`read_frame`], but retries across `WouldBlock`/`TimedOut` without
/// losing partially read header, length, mask, or payload bytes until
/// `should_stop` returns `true` or the in-progress message deadline elapses.
#[cfg(test)]
pub(crate) fn read_frame_with(
    reader: &mut impl Read,
    pending_text: &mut Option<PendingText>,
    should_stop: impl Fn() -> bool,
) -> Result<Frame, ReadError> {
    read_frame_with_deadline(reader, pending_text, WS_MESSAGE_DEADLINE, should_stop)
}

/// Reads a WebSocket frame with a configurable deadline for each message.
pub(crate) fn read_frame_with_deadline(
    reader: &mut impl Read,
    pending_text: &mut Option<PendingText>,
    message_budget: Duration,
    should_stop: impl Fn() -> bool,
) -> Result<Frame, ReadError> {
    loop {
        if should_stop() {
            return Err(ReadError::Eof);
        }
        let mut deadline = pending_text.as_ref().map(|p| p.started + message_budget);
        if deadline.is_some_and(|d| Instant::now() >= d) {
            *pending_text = None;
            return Err(ReadError::Io);
        }
        let mut head = [0u8; 2];
        read_exact_buf(
            reader,
            &mut head,
            true,
            &mut deadline,
            message_budget,
            &should_stop,
        )?;
        let fin = (head[0] & 0x80) != 0;
        if (head[0] & 0x70) != 0 {
            return Err(ReadError::Protocol);
        }
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        if !masked {
            return Err(ReadError::Protocol);
        }
        let len7 = head[1] & 0x7f;
        let len: u64 = match len7 {
            0..=125 => u64::from(len7),
            126 => {
                let mut ext = [0u8; 2];
                read_exact_buf(
                    reader,
                    &mut ext,
                    false,
                    &mut deadline,
                    message_budget,
                    &should_stop,
                )?;
                let value = u64::from(u16::from_be_bytes(ext));
                if value < 126 {
                    return Err(ReadError::Protocol);
                }
                value
            }
            _ => {
                let mut ext = [0u8; 8];
                read_exact_buf(
                    reader,
                    &mut ext,
                    false,
                    &mut deadline,
                    message_budget,
                    &should_stop,
                )?;
                let value = u64::from_be_bytes(ext);
                if (value >> 63) != 0 || value <= u64::from(u16::MAX) {
                    return Err(ReadError::Protocol);
                }
                value
            }
        };
        if opcode >= 0x08 && (!fin || len > 125) {
            return Err(ReadError::Protocol);
        }
        if len > MAX_PAYLOAD as u64 {
            return Err(ReadError::TooLarge);
        }
        let len = len as usize;
        let mut mask = [0u8; 4];
        read_exact_buf(
            reader,
            &mut mask,
            false,
            &mut deadline,
            message_budget,
            &should_stop,
        )?;
        let mut payload = vec![0u8; len];
        read_exact_buf(
            reader,
            &mut payload,
            false,
            &mut deadline,
            message_budget,
            &should_stop,
        )?;
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i & 3];
        }
        match opcode {
            0x08 => {
                validate_close_payload(&payload)?;
                return Ok(Frame::Close);
            }
            0x09 => return Ok(Frame::Ping(payload)),
            0x0a => return Ok(Frame::Pong(payload)),
            0x01 => {
                if pending_text.is_some() {
                    return Err(ReadError::Protocol);
                }
                if fin {
                    let text = String::from_utf8(payload).map_err(|_| ReadError::InvalidUtf8)?;
                    return Ok(Frame::Text(text));
                }
                *pending_text = Some(PendingText {
                    buf: payload,
                    fragments: 1,
                    started: Instant::now(),
                });
            }
            0x00 => {
                let Some(state) = pending_text.as_mut() else {
                    return Err(ReadError::Protocol);
                };
                state.fragments = state.fragments.saturating_add(1);
                if state.fragments > MAX_FRAGMENTS {
                    *pending_text = None;
                    return Err(ReadError::TooLarge);
                }
                if state.buf.len().saturating_add(payload.len()) > MAX_PAYLOAD {
                    *pending_text = None;
                    return Err(ReadError::TooLarge);
                }
                state.buf.extend_from_slice(&payload);
                if fin {
                    let state = pending_text.take().expect("pending text buffer");
                    let text = String::from_utf8(state.buf).map_err(|_| ReadError::InvalidUtf8)?;
                    return Ok(Frame::Text(text));
                }
            }
            0x02 if pending_text.is_none() => return Err(ReadError::Unsupported),
            _ => return Err(ReadError::Protocol),
        }
    }
}

/// Encodes an unmasked server-to-client frame per RFC 6455 into a byte vector.
/// Outgoing snapshot frames are not limited to `MAX_PAYLOAD`.
pub(crate) fn encode_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + payload.len());
    out.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len <= 125 {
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

pub(crate) fn encode_text(text: &str) -> Vec<u8> {
    encode_frame(0x01, text.as_bytes())
}

pub(crate) fn encode_ping() -> Vec<u8> {
    encode_frame(0x09, b"")
}

pub(crate) fn encode_pong(payload: &[u8]) -> Vec<u8> {
    let len = payload.len().min(125);
    encode_frame(0x0a, &payload[..len])
}

/// Encodes an RFC 6455 Close frame with a code and optional UTF-8 reason
/// (truncated to 123 bytes so the control frame fits in 125 bytes).
pub(crate) fn encode_close_reason(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = Vec::with_capacity(2 + reason.len().min(123));
    payload.extend_from_slice(&code.to_be_bytes());
    let mut end = reason.len().min(123);
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    payload.extend_from_slice(&reason.as_bytes()[..end]);
    encode_frame(0x08, &payload)
}

/// Writes an unmasked server-to-client frame per RFC 6455.
/// Outgoing snapshot frames are not limited to `MAX_PAYLOAD`.
#[cfg(test)]
pub(crate) fn write_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    writer.write_all(&encode_frame(opcode, payload))?;
    writer.flush()
}

#[cfg(test)]
pub(crate) fn write_text(writer: &mut impl Write, text: &str) -> io::Result<()> {
    write_frame(writer, 0x01, text.as_bytes())
}
