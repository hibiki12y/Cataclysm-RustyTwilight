//! Lossless varint+base64 packing for remembered square kind runs (`Kinds`).
//!
//! Trailing unknown (`0`) squares are omitted. Each run `(count, kind)` writes:
//! - single square (`count == 1`): `uleb128(kind << 1)`
//! - repeated run (`count >= 2`): `uleb128(((count - 2) << 1) | 1)` then `uleb128(kind)`
//!
//! The byte stream is encoded with standard RFC 4648 base64 (`=` padded).

use anyhow::{ensure, Context, Result};

use super::kinds::{Kinds, MAX_SQUARES};

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode `kinds` into compact varint+base64 form. Returns an empty string when
/// all squares have unknown kind (`0`).
pub(super) fn encode(kinds: &Kinds) -> String {
    let mut slice = kinds.as_slice();
    while slice.last() == Some(&0) {
        slice = &slice[..slice.len() - 1];
    }
    if slice.is_empty() {
        return String::new();
    }
    let mut buf = Vec::with_capacity(slice.len() / 2 + 8);
    let mut i = 0;
    while i < slice.len() {
        let kind = slice[i];
        let mut count = 1u32;
        while i + (count as usize) < slice.len() && slice[i + (count as usize)] == kind {
            count += 1;
        }
        if count == 1 {
            put_varint(&mut buf, u32::from(kind) << 1);
        } else {
            put_varint(&mut buf, ((count - 2) << 1) | 1);
            put_varint(&mut buf, u32::from(kind));
        }
        i += count as usize;
    }
    base64_encode(&buf)
}

/// Decode and strictly validate a base64-encoded varint kind-run stream.
pub(super) fn decode(encoded: &str) -> Result<Kinds> {
    ensure!(!encoded.is_empty(), "invalid packed remembered kinds");
    let bytes = base64_decode(encoded)?;
    let mut pos = 0usize;
    let mut squares = Vec::new();
    while pos < bytes.len() {
        let head = read_varint(&bytes, &mut pos)?;
        let (count, raw_kind) = if head & 1 == 0 {
            (1u32, head >> 1)
        } else {
            let count = (head >> 1)
                .checked_add(2)
                .context("invalid packed remembered kinds")?;
            let kind = read_varint(&bytes, &mut pos)?;
            (count, kind)
        };
        let kind = u16::try_from(raw_kind).context("invalid packed remembered kinds")?;
        let new_len = squares
            .len()
            .checked_add(count as usize)
            .context("invalid packed remembered kinds")?;
        ensure!(new_len <= MAX_SQUARES, "invalid packed remembered kinds");
        squares.resize(new_len, kind);
    }
    Ok(Kinds::from_squares(squares))
}

fn put_varint(buf: &mut Vec<u8>, mut value: u32) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            buf.push(byte);
            return;
        }
        buf.push(byte | 0x80);
    }
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u32> {
    let mut value = 0u32;
    let mut shift = 0u32;
    loop {
        let &byte = bytes.get(*pos).context("invalid packed remembered kinds")?;
        *pos += 1;
        ensure!(
            !(shift == 28 && byte > 0x0f),
            "invalid packed remembered kinds"
        );
        ensure!(!(byte == 0 && shift > 0), "invalid packed remembered kinds");
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut chunks = bytes.chunks_exact(3);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(B64_TABLE[(n & 0x3f) as usize] as char);
    }
    match chunks.remainder() {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(B64_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn b64_val(b: u8) -> Result<u8> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => anyhow::bail!("invalid packed remembered kinds"),
    }
}

fn base64_decode(input: &str) -> Result<Vec<u8>> {
    let raw = input.as_bytes();
    ensure!(
        !raw.is_empty() && raw.len() % 4 == 0,
        "invalid packed remembered kinds"
    );
    let mut out = Vec::with_capacity((raw.len() / 4) * 3);
    let last_start = raw.len() - 4;
    for (idx, chunk) in raw.chunks_exact(4).enumerate() {
        let is_last = idx * 4 == last_start;
        let v0 = b64_val(chunk[0])?;
        let v1 = b64_val(chunk[1])?;
        if chunk[2] == b'=' {
            ensure!(
                is_last && chunk[3] == b'=' && (v1 & 0x0f) == 0,
                "invalid packed remembered kinds"
            );
            out.push((v0 << 2) | (v1 >> 4));
        } else if chunk[3] == b'=' {
            ensure!(is_last, "invalid packed remembered kinds");
            let v2 = b64_val(chunk[2])?;
            ensure!((v2 & 0x03) == 0, "invalid packed remembered kinds");
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        } else {
            let v2 = b64_val(chunk[2])?;
            let v3 = b64_val(chunk[3])?;
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
            out.push((v2 << 6) | v3);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks: varint+base64 packing round-trips empty, sparse, trailing-zero,
    /// multi-byte kind ids (`>= 64`, `u16::MAX`), and long runs, and shrinks
    /// serialized JSON >2.5x on a mixed-flora 14,400-square synthetic zone.
    /// Why: `senses.zones.*.kinds` is ~1.4 MB (17%) of a 79-zone pioneer save.
    /// How: compare `encode -> decode` equality and JSON string sizes.
    #[test]
    fn round_trips_and_compacts_kinds() {
        assert_eq!(encode(&Kinds::default()), "");

        let mut kinds = Kinds::default();
        for sq in 2..10u32 {
            kinds.set(sq, 3);
        }
        kinds.set(10, 0);
        kinds.set(11, 70);
        kinds.set(12, u16::MAX);
        kinds.set(13, u16::MAX);
        kinds.set(18, 0);
        let packed = encode(&kinds);
        let decoded = decode(&packed).unwrap();
        assert!(decoded.known().eq(kinds.known()));
        assert_eq!(packed, encode(&decoded));

        let mut zone = Kinds::default();
        for sq in 0..14_400u32 {
            let k = match sq % 17 {
                0 => 12,
                1..=4 => 3,
                5..=10 => 7,
                11 => 140,
                _ => 2,
            };
            zone.set(sq, k);
        }
        let raw_len = serde_json::to_string(&zone).unwrap().len();
        let packed_zone = encode(&zone);
        let packed_len = serde_json::to_string(&packed_zone).unwrap().len();
        assert!(
            raw_len * 2 > packed_len * 5,
            "expected >2.5x shrink: raw={raw_len} packed={packed_len}"
        );
        assert!(decode(&packed_zone).unwrap().known().eq(zone.known()));
    }

    /// Checks: malformed base64 (empty, bad length, bad padding, whitespace,
    /// non-zero pad bits), non-canonical/truncated/overflowing varints,
    /// `kind > u16::MAX`, and `total > MAX_SQUARES` are all rejected.
    #[test]
    fn rejects_invalid_packed_kinds() {
        for bad_b64 in ["", "A", "AA=", "AB==", "A===", "AAB=", "AA==AA==", "AA\n="] {
            assert!(decode(bad_b64).is_err(), "expected error for {bad_b64:?}");
        }
        // Truncated varint: 0x81
        assert!(decode(&base64_encode(&[0x81])).is_err());
        // Non-canonical varint: 0x81 0x00
        assert!(decode(&base64_encode(&[0x81, 0x00])).is_err());
        // u32 overflow varint: 5th byte 0x10
        assert!(decode(&base64_encode(&[0x81, 0x80, 0x80, 0x80, 0x10])).is_err());
        // Single-square kind exceeding u16::MAX
        let mut kind_overflow = Vec::new();
        put_varint(&mut kind_overflow, (u32::from(u16::MAX) + 1) << 1);
        assert!(decode(&base64_encode(&kind_overflow)).is_err());
        // Run count exceeding MAX_SQUARES
        let mut len_overflow = Vec::new();
        put_varint(&mut len_overflow, (((MAX_SQUARES as u32) - 1) << 1) | 1);
        put_varint(&mut len_overflow, 1);
        assert!(decode(&base64_encode(&len_overflow)).is_err());
    }
}
