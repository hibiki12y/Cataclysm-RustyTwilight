//! Zero-dependency, zero-game-logic SoA compute kernels for Rusty Twilight.
//!
//! Default builds (`not(feature = "asm-kernels")`) enforce `#![forbid(unsafe_code)]`
//! and run 100% safe-Rust bit-exact integer reference implementations.
//! Opt-in `--features asm-kernels` enables runtime CPUID-dispatched AVX2/BMI1/BMI2
//! (and NEON on AArch64 when added) implementations strictly scoped inside private
//! `arch_*` modules. Set `CRT_KERNEL_BACKEND=scalar` to force the scalar backend
//! at runtime for differential testing.

#![cfg_attr(not(feature = "asm-kernels"), forbid(unsafe_code))]
#![cfg_attr(feature = "asm-kernels", deny(unsafe_code, unsafe_op_in_unsafe_fn))]

#[cfg(all(feature = "asm-kernels", target_arch = "aarch64"))]
mod arch_aarch64;
#[cfg(all(feature = "asm-kernels", target_arch = "x86_64"))]
mod arch_x86_64;
pub mod scalar;
mod types;

use std::sync::OnceLock;

pub use types::{
    octant_angle_bin, AutodriveBitboards, BBox, BitGrid256, DijkstraCostSoA, DijkstraScratchSoA,
    OctantShadowLut, ScentBox32, SignalCostSoA, SignalStateSoA, AUTODRIVE_HEADINGS, AUTODRIVE_ROWS,
    BIT_GRID_SIDE, CONE_LUT, DIJKSTRA_MAX_H, DIJKSTRA_MAX_W, DIJKSTRA_ROWS, DIJKSTRA_STRIDE,
    OCTANT_LUT_LEN, SHADOWCAST_RADIUS,
};

struct KernelTable {
    name: &'static str,
    los_ray: fn(&BitGrid256, [u16; 2], [u16; 2]) -> bool,
    fov_bresenham_box: fn(&BitGrid256, [u16; 2], u16, &mut BitGrid256),
    fov_shadowcast60: fn(&BitGrid256, [u16; 2], u16, &mut BitGrid256),
    spread_scent_box32: fn(&mut ScentBox32) -> u32,
    spread_signal: fn(&SignalCostSoA, &mut SignalStateSoA, BBox, u8, bool) -> u32,
    dijkstra_grid: fn(&DijkstraCostSoA, &mut DijkstraScratchSoA, [u16; 2], [u16; 2], u32) -> bool,
    scan_json_plain: fn(&[u8]) -> usize,
    skip_json_ws: fn(&[u8]) -> usize,
}

const SCALAR_TABLE: KernelTable = KernelTable {
    name: "scalar",
    los_ray: scalar::los_ray,
    fov_bresenham_box: scalar::fov_bresenham_box,
    fov_shadowcast60: scalar::fov_shadowcast60,
    spread_scent_box32: scalar::spread_scent_box32,
    spread_signal: scalar::spread_signal,
    dijkstra_grid: scalar::dijkstra_grid,
    scan_json_plain: scalar::scan_json_plain,
    skip_json_ws: scalar::skip_json_ws,
};

fn table() -> &'static KernelTable {
    static TABLE: OnceLock<KernelTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        if std::env::var_os("CRT_KERNEL_BACKEND").is_some_and(|v| v == "scalar") {
            return SCALAR_TABLE;
        }
        #[cfg(all(feature = "asm-kernels", target_arch = "x86_64"))]
        if arch_x86_64::detected() {
            return KernelTable {
                name: "x86_64-avx2-bmi2",
                los_ray: arch_x86_64::los_ray,
                fov_bresenham_box: arch_x86_64::fov_bresenham_box,
                fov_shadowcast60: arch_x86_64::fov_shadowcast60,
                spread_scent_box32: arch_x86_64::spread_scent_box32,
                spread_signal: arch_x86_64::spread_signal,
                dijkstra_grid: arch_x86_64::dijkstra_grid,
                scan_json_plain: arch_x86_64::scan_json_plain,
                skip_json_ws: arch_x86_64::skip_json_ws,
            };
        }
        #[cfg(all(feature = "asm-kernels", target_arch = "aarch64"))]
        if arch_aarch64::detected() {
            return arch_aarch64::table();
        }
        SCALAR_TABLE
    })
}

/// Active backend name selected at first dispatch (`"scalar"` or `"x86_64-avx2-bmi2"`).
pub fn backend_name() -> &'static str {
    table().name
}

/// Exact BN 2D `Point::line_to` line-of-sight check over `opaque`.
pub fn los_ray(opaque: &BitGrid256, from: [u16; 2], to: [u16; 2]) -> bool {
    (table().los_ray)(opaque, from, to)
}

/// Compute exact Bresenham visibility for tiles within Chebyshev `radius` of `origin`.
pub fn fov_bresenham_box(
    opaque: &BitGrid256,
    origin: [u16; 2],
    radius: u16,
    visible: &mut BitGrid256,
) {
    (table().fov_bresenham_box)(opaque, origin, radius, visible);
}

/// Integer 8-octant bitboard shadowcast for `radius <= 60`.
pub fn fov_shadowcast60(
    opaque: &BitGrid256,
    origin: [u16; 2],
    radius: u16,
    visible: &mut BitGrid256,
) {
    (table().fov_shadowcast60)(opaque, origin, radius, visible);
}

/// Relax a `32x32` bordered [`ScentBox32`] in-place to its unique fixed point.
pub fn spread_scent_box32(box32: &mut ScentBox32) -> u32 {
    (table().spread_scent_box32)(box32)
}

/// Relax a general [`SignalStateSoA`] (`Scent` or `Sound`) across `bbox`.
pub fn spread_signal(
    costs: &SignalCostSoA,
    state: &mut SignalStateSoA,
    bbox: BBox,
    max_sweeps: u8,
    seal_diagonals: bool,
) -> u32 {
    (table().spread_signal)(costs, state, bbox, max_sweeps, seal_diagonals)
}

/// Reverse Dijkstra over 1-tile-bordered `costs` from `goal` toward `origin`.
///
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
    (table().dijkstra_grid)(costs, scratch, origin, goal, limit)
}

/// Length of prefix of `text` containing no `"`, `\`, or ASCII control byte `< 0x20`.
pub fn scan_json_plain(text: &[u8]) -> usize {
    (table().scan_json_plain)(text)
}

/// Number of leading JSON whitespace bytes (`' '`, `'\t'`, `'\n'`, `'\r'`).
pub fn skip_json_ws(text: &[u8]) -> usize {
    (table().skip_json_ws)(text)
}

/// Pre-rotate local vehicle mount offsets into 8 `[u64; 32]` heading bitboards.
pub fn build_autodrive_bitboards(
    offsets: &[[i16; 2]],
    anchor_x: i16,
    anchor_y: i16,
) -> AutodriveBitboards {
    scalar::build_autodrive_bitboards(offsets, anchor_x, anchor_y)
}

/// Test whether a pre-rotated vehicle footprint overlaps any blocked tile.
pub fn footprint_clear(
    blocked: &BitGrid256,
    boards: &AutodriveBitboards,
    pos: [i16; 2],
    heading: usize,
) -> bool {
    scalar::footprint_clear(blocked, boards, pos, heading)
}

/// Rotate an integer vehicle offset `(dx, dy)` by heading index `0..8`.
pub fn rotate_heading(offset: [i16; 2], heading: usize) -> [i16; 2] {
    scalar::rotate_heading(offset, heading)
}
