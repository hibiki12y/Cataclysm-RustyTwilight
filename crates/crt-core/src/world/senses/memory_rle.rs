//! Lossless delta-RLE encoding for remembered map glyphs (`Trace::memory`).
//!
//! Each entry `(gap, count, glyph)` skips `gap` indices from the end of the
//! previous run and fills `count` consecutive squares with `glyph`.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use unicode_width::UnicodeWidthChar;

/// Maximum remembered squares accepted per zone, matching `kinds::MAX_SQUARES`.
const MAX_SQUARES: usize = 1 << 22;

/// One delta-RLE run: `(gap, count, glyph)`.
pub(super) type Run = (u32, u32, char);

/// Encode sorted `(square_index, glyph)` entries into delta-RLE runs.
pub(super) fn encode(memory: &BTreeMap<u32, char>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut prev_end: u64 = 0;
    for (&idx, &glyph) in memory {
        let idx64 = u64::from(idx);
        if let Some((_, count, last_glyph)) = runs.last_mut() {
            if idx64 == prev_end && *last_glyph == glyph {
                *count += 1;
                prev_end += 1;
                continue;
            }
        }
        let gap = u32::try_from(idx64 - prev_end).expect("monotonic memory index");
        runs.push((gap, 1, glyph));
        prev_end = idx64 + 1;
    }
    runs
}

/// Decode and validate delta-RLE runs back into `BTreeMap<u32, char>`.
pub(super) fn decode(runs: &[Run]) -> Result<BTreeMap<u32, char>> {
    let mut out = BTreeMap::new();
    let mut cursor: u64 = 0;
    let mut total: usize = 0;
    for &(gap, count, glyph) in runs {
        ensure!(count > 0, "invalid map memory run");
        ensure!(
            !glyph.is_control() && glyph.width() == Some(1),
            "invalid map memory"
        );
        cursor = cursor
            .checked_add(u64::from(gap))
            .context("invalid map memory run")?;
        let end = cursor
            .checked_add(u64::from(count))
            .context("invalid map memory run")?;
        ensure!(end <= u64::from(u32::MAX) + 1, "invalid map memory run");
        total = total
            .checked_add(count as usize)
            .context("invalid map memory run")?;
        ensure!(total <= MAX_SQUARES, "invalid map memory run");
        for i in cursor..end {
            out.insert(i as u32, glyph);
        }
        cursor = end;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks: delta-RLE round-trips empty, sparse, contiguous, and non-ASCII
    /// glyph maps and compacts a 7,800-tile field by >20x in JSON size.
    /// Why: multi-zone pioneer saves spend ~66% of bytes on `Trace::memory`.
    /// How: compare encode->decode equality and serialized JSON lengths.
    #[test]
    fn round_trips_and_compacts_large_memory() {
        assert!(encode(&BTreeMap::new()).is_empty());
        assert_eq!(decode(&[]).unwrap(), BTreeMap::new());

        let mut sparse = BTreeMap::new();
        sparse.insert(0, '#');
        sparse.insert(1, '#');
        sparse.insert(5, '.');
        sparse.insert(6, '.');
        sparse.insert(7, '.');
        sparse.insert(40, '·');
        let runs = encode(&sparse);
        assert_eq!(runs, vec![(0, 2, '#'), (3, 3, '.'), (32, 1, '·')]);
        assert_eq!(decode(&runs).unwrap(), sparse);

        let mut field = BTreeMap::new();
        for i in 1000..8800u32 {
            field.insert(i, if i % 97 == 0 { '"' } else { '.' });
        }
        let raw_len = serde_json::to_string(&field).unwrap().len();
        let field_runs = encode(&field);
        let rle_len = serde_json::to_string(&field_runs).unwrap().len();
        assert!(
            raw_len > rle_len * 20,
            "expected >20x shrink: raw={raw_len} rle={rle_len}"
        );
        assert_eq!(decode(&field_runs).unwrap(), field);
    }

    /// Checks: malformed RLE runs (zero length, control char, u32 overflow,
    /// over-cap total) are rejected instead of panicking or allocating huge maps.
    #[test]
    fn rejects_invalid_runs() {
        assert!(decode(&[(0, 0, '.')]).is_err());
        assert!(decode(&[(0, 1, '\n')]).is_err());
        assert!(decode(&[(u32::MAX, 2, '.')]).is_err());
        assert!(decode(&[(0, (MAX_SQUARES as u32) + 1, '.')]).is_err());
    }
}
