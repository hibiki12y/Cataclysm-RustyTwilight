//! Fixed-size, 32-byte aligned Structure-of-Arrays (SoA) buffers for
//! zero-allocation, bit-exact integer compute kernels.

/// Maximum grid side supported by [`BitGrid256`].
pub const BIT_GRID_SIDE: usize = 256;
/// Maximum shadowcast sight radius supported by [`OctantShadowLut`].
pub const SHADOWCAST_RADIUS: usize = 60;
/// Number of entries in [`OctantShadowLut::cones`]: `61 * 62 / 2 = 1891`.
pub const OCTANT_LUT_LEN: usize = (SHADOWCAST_RADIUS + 1) * (SHADOWCAST_RADIUS + 2) / 2;
/// Padded column stride for [`DijkstraCostSoA`] and [`DijkstraScratchSoA`].
pub const DIJKSTRA_STRIDE: usize = 160;
/// Padded row count for [`DijkstraCostSoA`] and [`DijkstraScratchSoA`].
pub const DIJKSTRA_ROWS: usize = 136;
/// Maximum active interior width (`DIJKSTRA_STRIDE - 2`).
pub const DIJKSTRA_MAX_W: usize = DIJKSTRA_STRIDE - 2;
/// Maximum active interior height (`DIJKSTRA_ROWS - 2`).
pub const DIJKSTRA_MAX_H: usize = DIJKSTRA_ROWS - 2;
/// Number of discrete autodrive headings.
pub const AUTODRIVE_HEADINGS: usize = 8;
/// Row count of a pre-rotated vehicle footprint bitboard.
pub const AUTODRIVE_ROWS: usize = 32;

/// 256-bit/row bitplane (`32 B = 1 YMM` per row). Covers `24x24`, `120x120`
/// (`3,840 B`), and `132x132` (`4,224 B`) maps inside L1d cache.
#[repr(C, align(32))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitGrid256 {
    /// Active rows are `0..height`, active bits are `0..width`.
    pub rows: [[u64; 4]; BIT_GRID_SIDE],
    /// Logical width in tiles (`0..=256`).
    pub width: u16,
    /// Logical height in tiles (`0..=256`).
    pub height: u16,
}

impl Default for BitGrid256 {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl BitGrid256 {
    /// Create a cleared grid with logical dimensions `(width, height)`.
    pub fn new(width: u16, height: u16) -> Self {
        assert!(usize::from(width) <= BIT_GRID_SIDE);
        assert!(usize::from(height) <= BIT_GRID_SIDE);
        Self {
            rows: [[0; 4]; BIT_GRID_SIDE],
            width,
            height,
        }
    }

    /// Clear all rows in `0..height`.
    pub fn clear(&mut self) {
        let h = usize::from(self.height).min(BIT_GRID_SIDE);
        for row in &mut self.rows[..h] {
            *row = [0; 4];
        }
    }

    /// Read bit `(x, y)`. Returns `false` if out of logical or backing bounds.
    #[inline]
    pub fn get(&self, x: u16, y: u16) -> bool {
        if x >= self.width
            || y >= self.height
            || usize::from(x) >= BIT_GRID_SIDE
            || usize::from(y) >= BIT_GRID_SIDE
        {
            return false;
        }
        let xi = usize::from(x);
        (self.rows[usize::from(y)][xi >> 6] & (1_u64 << (xi & 63))) != 0
    }

    /// Set or clear bit `(x, y)`. Panics if out of logical or backing bounds.
    #[inline]
    pub fn set(&mut self, x: u16, y: u16, value: bool) {
        self.assert_bounds();
        assert!(x < self.width && y < self.height);
        let xi = usize::from(x);
        let mask = 1_u64 << (xi & 63);
        let word = &mut self.rows[usize::from(y)][xi >> 6];
        if value {
            *word |= mask;
        } else {
            *word &= !mask;
        }
    }

    /// Assert that logical dimensions fit within the fixed backing array.
    #[inline]
    pub(crate) fn assert_bounds(&self) {
        assert!(
            usize::from(self.width) <= BIT_GRID_SIDE && usize::from(self.height) <= BIT_GRID_SIDE,
            "BitGrid256 dimensions ({}, {}) exceed {BIT_GRID_SIDE}",
            self.width,
            self.height
        );
    }
}

/// Zero-allocation `32x32` YMM-row-sized local scent box.
///
/// Caller maintains a 1-tile sentinel border around active interior rows
/// `1..=active_rows` and columns `1..=30`: `loss = 0xFF`, `pass = 0x00`,
/// `state = 0x00`.
#[repr(C, align(32))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScentBox32 {
    /// Destination loss: `26` normal, `52` `REDUCE_SCENT`, `255` impassable/border.
    pub loss: [[u8; 32]; 32],
    /// `0xFF` passable, `0x00` impassable/border.
    pub pass: [[u8; 32]; 32],
    /// Initial source strengths; overwritten in-place to the fixed point.
    pub state: [[u8; 32]; 32],
    /// Number of interior rows (`0..=30`, mapped to indices `1..=active_rows`).
    pub active_rows: u8,
}

impl Default for ScentBox32 {
    fn default() -> Self {
        Self {
            loss: [[0xFF; 32]; 32],
            pass: [[0; 32]; 32],
            state: [[0; 32]; 32],
            active_rows: 0,
        }
    }
}

/// Inclusive-exclusive rectangle for general signal propagation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BBox {
    /// Inclusive left column.
    pub x0: u16,
    /// Inclusive top row.
    pub y0: u16,
    /// Exclusive right column.
    pub x1: u16,
    /// Exclusive bottom row.
    pub y1: u16,
}

/// Dense SoA terrain penalty buffers for general [`SignalStateSoA`] spread
/// (supports both `Scent` and `Sound` over maps up to arbitrary size).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalCostSoA {
    /// Grid width in tiles.
    pub width: usize,
    /// Grid height in tiles.
    pub height: usize,
    /// Cardinal entry loss (for `Scent`: 26 / 52 / 255; for `Sound`: obstacle + 3).
    pub card_loss: Vec<u8>,
    /// Diagonal entry loss (for `Scent`: 26 / 52 / 255; for `Sound`: obstacle + 4).
    pub diag_loss: Vec<u8>,
    /// `0xFF` if passable for diagonal-corner sealing (`Scent`), `0x00` otherwise.
    pub pass: Vec<u8>,
}

impl SignalCostSoA {
    /// Allocate an all-blocked signal cost grid of size `width * height`.
    pub fn new(width: usize, height: usize) -> Self {
        let len = width.checked_mul(height).expect("signal grid overflow");
        Self {
            width,
            height,
            card_loss: vec![0xFF; len],
            diag_loss: vec![0xFF; len],
            pass: vec![0; len],
        }
    }
}

/// Dense byte-sized signal state buffer updated in-place to the fixed point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalStateSoA {
    /// Grid width in tiles.
    pub width: usize,
    /// Grid height in tiles.
    pub height: usize,
    /// Current signal strength per tile (`y * width + x`).
    pub values: Vec<u8>,
}

impl SignalStateSoA {
    /// Allocate a zero-initialized signal state grid of size `width * height`.
    pub fn new(width: usize, height: usize) -> Self {
        let len = width.checked_mul(height).expect("signal grid overflow");
        Self {
            width,
            height,
            values: vec![0; len],
        }
    }
}

/// Compile-time rational-slope shadow cones for `VIEW <= 60` octant shadowcasting.
#[repr(C, align(32))]
pub struct OctantShadowLut {
    /// Angular wedge mask for `(r, c)` at index `r * (r + 1) / 2 + c`,
    /// `0 <= c <= r <= 60`. Each bit `0..64` represents one equal slope bin
    /// across `[0, 1]`.
    pub cones: [u64; OCTANT_LUT_LEN],
    /// Precomputed slope bin `0..64` for `(r, c)`, avoiding integer division.
    pub bins: [u8; OCTANT_LUT_LEN],
}

/// Angular resolution for [`CONE_LUT`]: 64 equal slope bins covering `[0, 1]`
/// (since every octant covers slope `c / r` in `[0, 1]`).
const fn angular_wedge(r: usize, c: usize) -> u64 {
    if r == 0 {
        return 0;
    }
    // Blocker covers [c - 0.5, c + 0.5] x [r - 0.5, r + 0.5] in integer * 2 coords.
    // Lower edge slope: max(0, 2*c - 1) / (2*r + 1).
    // Upper edge slope: min(2*r - 1, 2*c + 1) / (2*r - 1).
    let low_num = if c == 0 { 0 } else { 2 * c - 1 };
    let low_den = 2 * r + 1;
    let high_num = {
        let h = 2 * c + 1;
        let max = 2 * r - 1;
        if h > max {
            max
        } else {
            h
        }
    };
    let high_den = 2 * r - 1;
    let mut mask = 0_u64;
    let mut bin = 0_usize;
    while bin < 64 {
        // Bin center slope is (2*bin + 1) / 128.
        let num = 2 * bin + 1;
        let ge_low = num * low_den >= low_num * 128;
        let le_high = num * high_den <= high_num * 128;
        if ge_low && le_high {
            mask |= 1_u64 << bin;
        }
        bin += 1;
    }
    mask
}

/// Maps row-column `(r, c)` (`0 <= c <= r <= 60`) to its angular bin `0..64`
/// covering `[bin / 64, (bin + 1) / 64)` (`(c * 64) / r`, clamped to `63`).
#[inline]
pub const fn octant_angle_bin(r: usize, c: usize) -> usize {
    if r == 0 {
        return 0;
    }
    let bin = (c * 64) / r;
    if bin > 63 {
        63
    } else {
        bin
    }
}

/// Precomputed shadow-cone and slope-bin tables for zero-division octant
/// shadowcasting.
pub const fn build_octant_shadow_lut() -> OctantShadowLut {
    let mut cones = [0_u64; OCTANT_LUT_LEN];
    let mut bins = [0_u8; OCTANT_LUT_LEN];
    let mut r = 0_usize;
    while r <= SHADOWCAST_RADIUS {
        let base = r * (r + 1) / 2;
        let mut c = 0_usize;
        while c <= r {
            cones[base + c] = angular_wedge(r, c);
            bins[base + c] = octant_angle_bin(r, c) as u8;
            c += 1;
        }
        r += 1;
    }
    OctantShadowLut { cones, bins }
}

/// Compile-time shadow-cone table shared by scalar and BMI1/BMI2 kernels.
pub static CONE_LUT: OctantShadowLut = build_octant_shadow_lut();

/// Prebaked 1-tile-bordered pathfinding cost SoA buffers.
///
/// Active interior coordinates are `x in 1..=width`, `y in 1..=height`.
/// Border tiles (`x == 0`, `x == width + 1`, `y == 0`, `y == height + 1`)
/// hold `enter_extra = u32::MAX` and `move_cost = 0`.
#[repr(C, align(32))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DijkstraCostSoA {
    /// Active interior width (`0..=DIJKSTRA_MAX_W`).
    pub width: u16,
    /// Active interior height (`0..=DIJKSTRA_MAX_H`).
    pub height: u16,
    /// Extra penalty to enter tile `(x, y)`; `u32::MAX` means closed/impassable.
    pub enter_extra: [[u32; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
    /// Raw tile move cost (`0` if obstacle/door/bash).
    pub move_cost: [[u16; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
}

impl Default for DijkstraCostSoA {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl DijkstraCostSoA {
    /// Allocate a closed cost buffer with logical interior `(width, height)`.
    pub fn new(width: u16, height: u16) -> Self {
        assert!(usize::from(width) <= DIJKSTRA_MAX_W);
        assert!(usize::from(height) <= DIJKSTRA_MAX_H);
        Self {
            width,
            height,
            enter_extra: [[u32::MAX; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
            move_cost: [[0; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
        }
    }
}

/// Reusable scratch buffer for [`crate::dijkstra_grid`].
#[repr(C, align(32))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DijkstraScratchSoA {
    /// Best total cost from `(x, y)` to goal; `u32::MAX` means unreachable/unvisited.
    pub best: [[u32; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
    /// 2-level radix bucket queue top mask (`0..=32` bit-diff buckets).
    pub top_mask: u64,
    /// Optional secondary mask scratch preserved for API compatibility.
    pub mid_mask: [u64; 64],
}

impl Default for DijkstraScratchSoA {
    fn default() -> Self {
        Self {
            best: [[u32::MAX; DIJKSTRA_STRIDE]; DIJKSTRA_ROWS],
            top_mask: 0,
            mid_mask: [0; 64],
        }
    }
}

impl DijkstraScratchSoA {
    /// Reset `best` across the padded rectangle covering `(width, height)`.
    pub fn reset(&mut self, width: u16, height: u16) {
        let w = usize::from(width) + 2;
        let h = usize::from(height) + 2;
        assert!(w <= DIJKSTRA_STRIDE && h <= DIJKSTRA_ROWS);
        for row in &mut self.best[..h] {
            row[..w].fill(u32::MAX);
        }
        self.top_mask = 0;
        self.mid_mask = [0; 64];
    }
}

/// Pre-rotated 8-heading `[u64; 32]` vehicle footprint bitboards (`2 KiB`).
///
/// Heading index `0..8` matches clockwise 45-degree steps starting at East
/// (`(dx, dy)` rotated by `heading * 45 deg`). Each footprint fits within a
/// `32x32` window anchored at `(anchor_x, anchor_y)` relative to the vehicle
/// origin `(0, 0)`.
#[repr(C, align(32))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutodriveBitboards {
    /// One row bitmask per `dy` offset in `-anchor_y..32-anchor_y`.
    pub masks: [[u64; AUTODRIVE_ROWS]; AUTODRIVE_HEADINGS],
    /// Column bit index corresponding to local vehicle origin `dx = 0`.
    pub anchor_x: i16,
    /// Row index corresponding to local vehicle origin `dy = 0`.
    pub anchor_y: i16,
}

impl Default for AutodriveBitboards {
    fn default() -> Self {
        Self {
            masks: [[0; AUTODRIVE_ROWS]; AUTODRIVE_HEADINGS],
            anchor_x: 16,
            anchor_y: 16,
        }
    }
}
