//! 100% safe-Rust, zero-dependency scalar reference implementations.
//!
//! Every accelerated backend in `arch_x86_64` / `arch_aarch64` must match
//! these functions bit-for-bit on all inputs.

use crate::types::{
    AutodriveBitboards, BBox, BitGrid256, DijkstraCostSoA, DijkstraScratchSoA, ScentBox32,
    SignalCostSoA, SignalStateSoA, AUTODRIVE_HEADINGS, AUTODRIVE_ROWS, CONE_LUT, SHADOWCAST_RADIUS,
};

/// Exact BN 2D `Point::line_to` LOS check (matches `crates/crt-core/src/geometry.rs:56-82`).
///
/// Intervening squares only: `from` and `to` themselves do not block sight.
pub fn los_ray(opaque: &BitGrid256, from: [u16; 2], to: [u16; 2]) -> bool {
    opaque.assert_bounds();
    assert!(from[0] < opaque.width && from[1] < opaque.height);
    assert!(to[0] < opaque.width && to[1] < opaque.height);
    let (mut x, mut y) = (i32::from(from[0]), i32::from(from[1]));
    let (dx_raw, dy_raw) = (i32::from(to[0]) - x, i32::from(to[1]) - y);
    let (sx, sy) = (dx_raw.signum(), dy_raw.signum());
    let (dx, dy) = (dx_raw.abs(), dy_raw.abs());
    let steps = dx.max(dy);
    if steps <= 1 {
        return true;
    }
    let maj = dx.max(dy);
    let min = dx.min(dy);
    let mut error = 0_i32;
    for _ in 0..(steps - 1) {
        let advance_both = dx == dy || error > 0;
        if dx > dy || advance_both {
            x += sx;
        }
        if dy > dx || advance_both {
            y += sy;
        }
        if advance_both {
            error -= maj;
        }
        error += min;
        let xi = x as usize;
        let yi = y as usize;
        if (opaque.rows[yi][xi >> 6] & (1_u64 << (xi & 63))) != 0 {
            return false;
        }
    }
    true
}

/// Fill `visible` for every tile within Chebyshev `radius` of `origin` using
/// exact BN `Point::line_to` rays.
pub fn fov_bresenham_box(
    opaque: &BitGrid256,
    origin: [u16; 2],
    radius: u16,
    visible: &mut BitGrid256,
) {
    opaque.assert_bounds();
    visible.assert_bounds();
    assert!(origin[0] < opaque.width && origin[1] < opaque.height);
    assert_eq!(opaque.width, visible.width);
    assert_eq!(opaque.height, visible.height);
    visible.clear();
    let x0 = origin[0].saturating_sub(radius);
    let y0 = origin[1].saturating_sub(radius);
    let x1 = origin[0].saturating_add(radius).min(opaque.width - 1);
    let y1 = origin[1].saturating_add(radius).min(opaque.height - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            if los_ray(opaque, origin, [x, y]) {
                visible.set(x, y, true);
            }
        }
    }
}

/// Map `(octant, r, c)` (`0 <= c <= r <= 60`) to signed `(dx, dy)` offset.
#[inline]
pub(crate) fn octant_offset(octant: usize, r: i32, c: i32) -> (i32, i32) {
    match octant {
        0 => (r, c),
        1 => (c, r),
        2 => (-c, r),
        3 => (-r, c),
        4 => (-r, -c),
        5 => (-c, -r),
        6 => (c, -r),
        _ => (r, -c),
    }
}

/// Extract one octant's opacity rows (`[u64; 61]`) from `opaque` around `origin`.
pub(crate) fn extract_octant(
    opaque: &BitGrid256,
    origin: [u16; 2],
    radius: usize,
    octant: usize,
) -> [u64; SHADOWCAST_RADIUS + 1] {
    let mut rows = [0_u64; SHADOWCAST_RADIUS + 1];
    let w = i32::from(opaque.width);
    let h = i32::from(opaque.height);
    let ox = i32::from(origin[0]);
    let oy = i32::from(origin[1]);
    for (r, slot) in rows.iter_mut().enumerate().take(radius + 1).skip(1) {
        let mut bits = 0_u64;
        for c in 0..=r {
            let (dx, dy) = octant_offset(octant, r as i32, c as i32);
            let x = ox + dx;
            let y = oy + dy;
            if x < 0 || y < 0 || x >= w || y >= h {
                bits |= 1_u64 << c;
            } else {
                let xu = x as usize;
                let yu = y as usize;
                if (opaque.rows[yu][xu >> 6] & (1_u64 << (xu & 63))) != 0 {
                    bits |= 1_u64 << c;
                }
            }
        }
        *slot = bits;
    }
    rows
}

/// Write visible octant rows back into `visible`.
pub(crate) fn scatter_octant(
    visible: &mut BitGrid256,
    origin: [u16; 2],
    radius: usize,
    octant: usize,
    vis_oct: &[u64; SHADOWCAST_RADIUS + 1],
) {
    let w = i32::from(visible.width);
    let h = i32::from(visible.height);
    let ox = i32::from(origin[0]);
    let oy = i32::from(origin[1]);
    for (r, &row_bits) in vis_oct.iter().enumerate().take(radius + 1).skip(1) {
        let mut bits = row_bits;
        while bits != 0 {
            let c = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let (dx, dy) = octant_offset(octant, r as i32, c as i32);
            let x = ox + dx;
            let y = oy + dy;
            if x >= 0 && y >= 0 && x < w && y < h {
                let xu = x as usize;
                let yu = y as usize;
                visible.rows[yu][xu >> 6] |= 1_u64 << (xu & 63);
            }
        }
    }
}

/// Compute visibility for one octant using the 64-bin angular horizon bitboard.
pub(crate) fn shadowcast_octant60(
    opaque_oct: &[u64; SHADOWCAST_RADIUS + 1],
    vis_oct: &mut [u64; SHADOWCAST_RADIUS + 1],
    radius: usize,
) {
    vis_oct[0] = 1;
    let mut horizon = u64::MAX;
    let mut lut_base = 1_usize;
    for r in 1..=radius {
        if horizon == 0 {
            for slot in &mut vis_oct[r..=radius] {
                *slot = 0;
            }
            return;
        }
        let mut vis_row = 0_u64;
        let opq_row = opaque_oct[r];
        let mut new_horizon = horizon;
        for c in 0..=r {
            let bin_bit = 1_u64 << CONE_LUT.bins[lut_base + c];
            if (horizon & bin_bit) != 0 {
                vis_row |= 1_u64 << c;
                if (opq_row & (1_u64 << c)) != 0 {
                    new_horizon &= !CONE_LUT.cones[lut_base + c];
                }
            }
        }
        vis_oct[r] = vis_row;
        horizon = new_horizon;
        lut_base += r + 1;
    }
}

/// Integer 8-octant bitboard shadowcast for `radius <= 60` (`SHADOWCAST_RADIUS`).
pub fn fov_shadowcast60(
    opaque: &BitGrid256,
    origin: [u16; 2],
    radius: u16,
    visible: &mut BitGrid256,
) {
    opaque.assert_bounds();
    visible.assert_bounds();
    assert!(origin[0] < opaque.width && origin[1] < opaque.height);
    assert_eq!(opaque.width, visible.width);
    assert_eq!(opaque.height, visible.height);
    let rad = usize::from(radius).min(SHADOWCAST_RADIUS);
    visible.clear();
    visible.set(origin[0], origin[1], true);
    for octant in 0..8 {
        let opq = extract_octant(opaque, origin, rad, octant);
        let mut vis = [0_u64; SHADOWCAST_RADIUS + 1];
        shadowcast_octant60(&opq, &mut vis, rad);
        scatter_octant(visible, origin, rad, octant, &vis);
    }
}

/// Exact relaxation of [`ScentBox32`] using row-Jacobi horizontal reads and
/// vertical Gauss-Seidel top-to-bottom then bottom-to-top sweeps. Returns the
/// number of sweeps performed.
///
/// Matches `Signal::Scent.spread` (`crates/crt-core/src/world/senses/field.rs:30-118`)
/// identically at the fixed point, including sealed diagonal corners.
pub fn spread_scent_box32(box32: &mut ScentBox32) -> u32 {
    let rows = usize::from(box32.active_rows);
    assert!(rows <= 30, "ScentBox32 active_rows must be <= 30");
    if rows == 0 {
        return 0;
    }
    let mut sweeps = 0_u32;
    loop {
        let mut changed = false;
        let forward = sweeps & 1 == 0;
        for step in 0..rows {
            let y = if forward { 1 + step } else { rows - step };
            let cur = box32.state[y];
            for x in 1..=30 {
                let st_curr = cur[x];
                let p_above = box32.pass[y - 1][x];
                let p_below = box32.pass[y + 1][x];
                let p_west = box32.pass[y][x - 1];
                let p_east = box32.pass[y][x + 1];

                let mut best = box32.state[y - 1][x];
                best = best.max(box32.state[y - 1][x - 1] & (p_above | p_west));
                best = best.max(box32.state[y - 1][x + 1] & (p_above | p_east));
                best = best.max(cur[x - 1]);
                best = best.max(cur[x + 1]);
                best = best.max(box32.state[y + 1][x]);
                best = best.max(box32.state[y + 1][x - 1] & (p_below | p_west));
                best = best.max(box32.state[y + 1][x + 1] & (p_below | p_east));

                let next = best.saturating_sub(box32.loss[y][x]).max(st_curr);
                if next != st_curr {
                    box32.state[y][x] = next;
                    changed = true;
                }
            }
        }
        sweeps += 1;
        if !changed {
            return sweeps;
        }
    }
}

/// General monotonic 8-neighbor signal spread (`Scent` or `Sound`) over `bbox`
/// clamped to `0..width`/`0..height`, using row-Jacobi horizontal reads and
/// vertical Gauss-Seidel sweeps. Returns sweeps executed until convergence or
/// `max_sweeps`.
pub fn spread_signal(
    costs: &SignalCostSoA,
    state: &mut SignalStateSoA,
    bbox: BBox,
    max_sweeps: u8,
    seal_diagonals: bool,
) -> u32 {
    let expected = costs
        .width
        .checked_mul(costs.height)
        .expect("grid overflow");
    assert_eq!(costs.card_loss.len(), expected);
    assert_eq!(costs.diag_loss.len(), expected);
    assert_eq!(costs.pass.len(), expected);
    assert_eq!(state.width, costs.width);
    assert_eq!(state.height, costs.height);
    assert_eq!(state.values.len(), expected);

    let x0 = usize::from(bbox.x0).min(costs.width);
    let y0 = usize::from(bbox.y0).min(costs.height);
    let x1 = usize::from(bbox.x1).min(costs.width);
    let y1 = usize::from(bbox.y1).min(costs.height);
    if x0 >= x1 || y0 >= y1 || max_sweeps == 0 {
        return 0;
    }
    let w = costs.width;
    let h = costs.height;
    let mut row_buf = vec![0_u8; w];
    let mut sweeps = 0_u32;
    while sweeps < u32::from(max_sweeps) {
        let mut changed = false;
        let forward = sweeps & 1 == 0;
        let dy_count = y1 - y0;
        for step in 0..dy_count {
            let y = if forward { y0 + step } else { y1 - 1 - step };
            let row = y * w;
            row_buf.copy_from_slice(&state.values[row..row + w]);
            for x in x0..x1 {
                let idx = row + x;
                let curr = row_buf[x];
                let card_loss = costs.card_loss[idx];
                let diag_loss = costs.diag_loss[idx];

                let mut card_best = 0_u8;
                let mut diag_best = 0_u8;
                let p_n = if y > 0 { costs.pass[idx - w] } else { 0 };
                let p_s = if y + 1 < h { costs.pass[idx + w] } else { 0 };
                let p_w = if x > 0 { costs.pass[idx - 1] } else { 0 };
                let p_e = if x + 1 < w { costs.pass[idx + 1] } else { 0 };

                if y > 0 {
                    card_best = card_best.max(state.values[idx - w]);
                    if x > 0 {
                        let ok = if seal_diagonals { p_n | p_w } else { 0xFF };
                        diag_best = diag_best.max(state.values[idx - w - 1] & ok);
                    }
                    if x + 1 < w {
                        let ok = if seal_diagonals { p_n | p_e } else { 0xFF };
                        diag_best = diag_best.max(state.values[idx - w + 1] & ok);
                    }
                }
                if x > 0 {
                    card_best = card_best.max(row_buf[x - 1]);
                }
                if x + 1 < w {
                    card_best = card_best.max(row_buf[x + 1]);
                }
                if y + 1 < h {
                    card_best = card_best.max(state.values[idx + w]);
                    if x > 0 {
                        let ok = if seal_diagonals { p_s | p_w } else { 0xFF };
                        diag_best = diag_best.max(state.values[idx + w - 1] & ok);
                    }
                    if x + 1 < w {
                        let ok = if seal_diagonals { p_s | p_e } else { 0xFF };
                        diag_best = diag_best.max(state.values[idx + w + 1] & ok);
                    }
                }

                let next = card_best
                    .saturating_sub(card_loss)
                    .max(diag_best.saturating_sub(diag_loss))
                    .max(curr);
                if next != curr {
                    state.values[idx] = next;
                    changed = true;
                }
            }
        }
        sweeps += 1;
        if !changed {
            return sweeps;
        }
    }
    sweeps
}

/// Reverse Dijkstra over `costs` from `goal` toward `origin` with cost cap
/// `limit` (matches `crates/crt-core/src/world/chase/gait.rs:530-564`).
///
/// Coordinates `origin` and `goal` are 1-based interior indices (`1..=width`,
/// `1..=height`). Returns `true` iff `origin` is reachable within `limit`.
/// Exact `best` parity across backends holds for `best[origin]` and all tiles
/// with `best < best[origin]` (equal-cost tie-pop order can differ at
/// `best == best[origin]` on arbitrary zero-cost chains).
pub fn dijkstra_grid(
    costs: &DijkstraCostSoA,
    scratch: &mut DijkstraScratchSoA,
    origin: [u16; 2],
    goal: [u16; 2],
    limit: u32,
) -> bool {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    let w = costs.width;
    let h = costs.height;
    assert!(origin[0] >= 1 && origin[0] <= w && origin[1] >= 1 && origin[1] <= h);
    assert!(goal[0] >= 1 && goal[0] <= w && goal[1] >= 1 && goal[1] <= h);

    scratch.reset(w, h);
    scratch.best[usize::from(goal[1])][usize::from(goal[0])] = 0;
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((0_u32, goal[1], goal[0])));
    let (ox, oy) = (origin[0], origin[1]);
    let dirs: [(i32, i32, u32); 8] = [
        (0, -1, 50),
        (1, -1, 75),
        (1, 0, 50),
        (1, 1, 75),
        (0, 1, 50),
        (-1, 1, 75),
        (-1, 0, 50),
        (-1, -1, 75),
    ];
    while let Some(Reverse((sum, y, x))) = queue.pop() {
        let yi = usize::from(y);
        let xi = usize::from(x);
        if sum > scratch.best[yi][xi] {
            continue;
        }
        if x == ox && y == oy {
            break;
        }
        let extra = costs.enter_extra[yi][xi];
        if extra == u32::MAX {
            continue;
        }
        let base = sum.saturating_add(extra);
        for &(dx, dy, mult) in &dirs {
            let nx = (i32::from(x) + dx) as usize;
            let ny = (i32::from(y) + dy) as usize;
            if nx == 0 || ny == 0 || nx > usize::from(w) || ny > usize::from(h) {
                continue;
            }
            let step = u32::from(costs.move_cost[ny][nx]).saturating_mul(mult);
            let total = base.saturating_add(step);
            if total <= limit && total < scratch.best[ny][nx] {
                scratch.best[ny][nx] = total;
                queue.push(Reverse((total, ny as u16, nx as u16)));
            }
        }
    }
    scratch.best[usize::from(oy)][usize::from(ox)] != u32::MAX
}

/// Length of the prefix of `text` without a quote (`"`), backslash (`\`), or
/// ASCII control byte (`< 0x20`). UTF-8 multi-byte bytes (`>= 0x80`) pass.
pub fn scan_json_plain(text: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let below = |word: u64, limit: u64| word.wrapping_sub(ONES * limit) & !word & HIGH;
    let equal = |word: u64, byte: u8| below(word ^ (ONES * u64::from(byte)), 1);
    let mut at = 0;
    while let Some(chunk) = text.get(at..at + 8) {
        let word = u64::from_le_bytes(chunk.try_into().expect("eight bytes"));
        let stop = below(word, 0x20) | equal(word, b'"') | equal(word, b'\\');
        if stop != 0 {
            return at + stop.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    let special = |&b: &u8| b < 0x20 || b == b'"' || b == b'\\';
    let rest = &text[at..];
    at + rest.iter().position(special).unwrap_or(rest.len())
}

/// Number of leading JSON whitespace bytes (`' '`, `'\t'`, `'\n'`, `'\r'`).
pub fn skip_json_ws(text: &[u8]) -> usize {
    text.iter()
        .position(|&b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        .unwrap_or(text.len())
}

/// Rotate an integer vehicle part offset `(dx, dy)` by heading index `0..8`
/// (`0` = East, clockwise in screen coords where `+y` is South), matching
/// `crt_core::world::vehicles::turned` square-ring bijection exactly.
#[inline]
pub fn rotate_heading(offset: [i16; 2], heading: usize) -> [i16; 2] {
    let (x, y) = (i32::from(offset[0]), i32::from(offset[1]));
    let r = x.abs().max(y.abs());
    let (a, b) = ((x - y).clamp(-r, r), (x + y).clamp(-r, r));
    let (rx, ry) = match heading & 7 {
        0 => (x, y),   // East
        1 => (a, b),   // SouthEast
        2 => (-y, x),  // South
        3 => (-b, a),  // SouthWest
        4 => (-x, -y), // West
        5 => (-a, -b), // NorthWest
        6 => (y, -x),  // North
        _ => (b, -a),  // NorthEast
    };
    [rx as i16, ry as i16]
}

/// Build pre-rotated `[u64; 32]` footprint bitboards for all 8 headings from
/// local `(dx, dy)` vehicle mount coordinates. Coordinates outside
/// `[-anchor_x, 63 - anchor_x] x [-anchor_y, 31 - anchor_y]` panic.
pub fn build_autodrive_bitboards(
    offsets: &[[i16; 2]],
    anchor_x: i16,
    anchor_y: i16,
) -> AutodriveBitboards {
    let mut boards = AutodriveBitboards {
        masks: [[0; AUTODRIVE_ROWS]; AUTODRIVE_HEADINGS],
        anchor_x,
        anchor_y,
    };
    for (heading, grid) in boards.masks.iter_mut().enumerate() {
        for &offset in offsets {
            let [rx, ry] = rotate_heading(offset, heading);
            let col = i32::from(rx) + i32::from(anchor_x);
            let row = i32::from(ry) + i32::from(anchor_y);
            assert!(
                (0..64).contains(&col) && (0..AUTODRIVE_ROWS as i32).contains(&row),
                "rotated offset ({rx}, {ry}) out of 64x32 bitboard"
            );
            grid[row as usize] |= 1_u64 << (col as u32);
        }
    }
    boards
}

/// Check whether `boards` at `(x, y)` and `heading` (`0..8`) overlaps zero set
/// obstacle bits in `blocked`. Out-of-bounds footprint bits count as blocked.
pub fn footprint_clear(
    blocked: &BitGrid256,
    boards: &AutodriveBitboards,
    pos: [i16; 2],
    heading: usize,
) -> bool {
    blocked.assert_bounds();
    let mask_rows = &boards.masks[heading & 7];
    let base_x = i32::from(pos[0]) - i32::from(boards.anchor_x);
    let base_y = i32::from(pos[1]) - i32::from(boards.anchor_y);
    let width = i32::from(blocked.width);
    let height = i32::from(blocked.height);
    for (row_idx, &footprint_mask) in mask_rows.iter().enumerate() {
        if footprint_mask == 0 {
            continue;
        }
        let map_y = base_y + row_idx as i32;
        if map_y < 0 || map_y >= height {
            return false;
        }
        let row = &blocked.rows[map_y as usize];
        // Check footprint bits against shifted 256-bit blocked row.
        let mut bits = footprint_mask;
        while bits != 0 {
            let col = bits.trailing_zeros() as i32;
            bits &= bits - 1;
            let map_x = base_x + col;
            if map_x < 0 || map_x >= width {
                return false;
            }
            let xu = map_x as usize;
            if (row[xu >> 6] & (1_u64 << (xu & 63))) != 0 {
                return false;
            }
        }
    }
    true
}
