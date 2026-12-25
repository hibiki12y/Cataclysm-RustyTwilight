//! Pure-Rust RFC 6455 WebSocket handshake (SHA-1 + Base64) and frame codec.

use std::io::{self, Read, Write};

use super::http::Request;

/// Maximum incoming WebSocket message size (64 KiB).
pub(crate) const MAX_PAYLOAD: usize = 64 * 1024;
/// RFC 6455 WebSocket GUID appended to `Sec-WebSocket-Key`.
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Base64 encoding alphabet.
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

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
    /// Incoming frame or fragmented message exceeded `MAX_PAYLOAD`.
    TooLarge,
    /// Malformed frame, unmasked client frame, or unsupported opcode.
    Protocol,
    /// Invalid UTF-8 in a text frame.
    InvalidUtf8,
    /// Underlying read error.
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

fn origin_matches_host(origin: &str, host: &str) -> bool {
    let rest = if origin.len() >= 7 && origin[..7].eq_ignore_ascii_case("http://") {
        &origin[7..]
    } else if origin.len() >= 8 && origin[..8].eq_ignore_ascii_case("https://") {
        &origin[8..]
    } else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    !authority.is_empty() && authority.eq_ignore_ascii_case(host.trim())
}

/// Validates RFC 6455 HTTP upgrade headers and returns the client key.
pub(crate) fn validate_upgrade(req: &Request) -> Result<String, (u16, &'static str)> {
    if req.method != "GET" {
        return Err((405, "Method Not Allowed"));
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
    if key.is_empty() || key.len() > 128 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err((400, "Bad Request"));
    }
    if let Some(origin) = req.header("origin").map(str::trim) {
        let Some(host) = req.header("host") else {
            return Err((403, "Forbidden"));
        };
        if !origin_matches_host(origin, host) {
            return Err((403, "Forbidden"));
        }
    }
    Ok(key.to_owned())
}

/// Writes the HTTP 101 Switching Protocols handshake reply.
pub(crate) fn write_handshake(writer: &mut impl Write, client_key: &str) -> io::Result<()> {
    let accept = accept_key(client_key);
    write!(
        writer,
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    )?;
    writer.flush()
}

fn read_exact_buf(
    reader: &mut impl Read,
    buf: &mut [u8],
    allow_eof_at_zero: bool,
    should_stop: &impl Fn() -> bool,
) -> Result<(), ReadError> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) if allow_eof_at_zero && filled == 0 => return Err(ReadError::Eof),
            Ok(0) => return Err(ReadError::Io),
            Ok(n) => filled += n,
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
                continue;
            }
            Err(_) => return Err(ReadError::Io),
        }
    }
    Ok(())
}

/// Reads one masked client frame (assembling fragmented text messages up to
/// `MAX_PAYLOAD`). Control frames interleaved inside a fragmented text message
/// are returned directly.
#[cfg(test)]
pub(crate) fn read_frame(
    reader: &mut impl Read,
    pending_text: &mut Option<Vec<u8>>,
) -> Result<Frame, ReadError> {
    read_frame_with(reader, pending_text, || false)
}

/// Like [`read_frame`], but retries across `WouldBlock`/`TimedOut` without
/// losing partially read header, length, mask, or payload bytes until
/// `should_stop` returns `true`.
pub(crate) fn read_frame_with(
    reader: &mut impl Read,
    pending_text: &mut Option<Vec<u8>>,
    should_stop: impl Fn() -> bool,
) -> Result<Frame, ReadError> {
    loop {
        let mut head = [0u8; 2];
        read_exact_buf(reader, &mut head, true, &should_stop)?;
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
                read_exact_buf(reader, &mut ext, false, &should_stop)?;
                u64::from(u16::from_be_bytes(ext))
            }
            _ => {
                let mut ext = [0u8; 8];
                read_exact_buf(reader, &mut ext, false, &should_stop)?;
                let value = u64::from_be_bytes(ext);
                if (value >> 63) != 0 {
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
        read_exact_buf(reader, &mut mask, false, &should_stop)?;
        let mut payload = vec![0u8; len];
        read_exact_buf(reader, &mut payload, false, &should_stop)?;
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i & 3];
        }
        match opcode {
            0x08 => return Ok(Frame::Close),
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
                *pending_text = Some(payload);
            }
            0x00 => {
                let Some(buf) = pending_text.as_mut() else {
                    return Err(ReadError::Protocol);
                };
                if buf.len().saturating_add(payload.len()) > MAX_PAYLOAD {
                    *pending_text = None;
                    return Err(ReadError::TooLarge);
                }
                buf.extend_from_slice(&payload);
                if fin {
                    let bytes = pending_text.take().expect("pending text buffer");
                    let text = String::from_utf8(bytes).map_err(|_| ReadError::InvalidUtf8)?;
                    return Ok(Frame::Text(text));
                }
            }
            _ => return Err(ReadError::Protocol),
        }
    }
}

/// Writes an unmasked server-to-client frame per RFC 6455.
/// Outgoing snapshot frames are not limited to `MAX_PAYLOAD`.
pub(crate) fn write_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len <= 125 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
}

pub(crate) fn write_text(writer: &mut impl Write, text: &str) -> io::Result<()> {
    write_frame(writer, 0x01, text.as_bytes())
}

pub(crate) fn write_pong(writer: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let len = payload.len().min(125);
    write_frame(writer, 0x0a, &payload[..len])
}

pub(crate) fn write_close(writer: &mut impl Write, code: u16) -> io::Result<()> {
    write_frame(writer, 0x08, &code.to_be_bytes())
}
