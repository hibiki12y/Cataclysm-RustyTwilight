//! Hand-written `x86_64` AVX2/BMI1/BMI2 kernels (`asm!` for `[TIER-1.1]`,
//! `[TIER-1.2]`, `[TIER-1.3]`, intrinsics for `[TIER-1.4]` and `[TIER-1.5]`).
//!
//! All dimension checks happen in safe Rust before entering `arch_x86_64`.

#![allow(unsafe_code, unused_unsafe)]

use core::arch::{
    asm,
    x86_64::{
        __m256i, _mm256_add_epi32, _mm256_and_si256, _mm256_blendv_epi8, _mm256_cmpeq_epi8,
        _mm256_cmpgt_epi32, _mm256_loadu_si256, _mm256_max_epu8, _mm256_movemask_epi8,
        _mm256_movemask_ps, _mm256_or_si256, _mm256_set1_epi32, _mm256_set1_epi8,
        _mm256_setr_epi32, _mm256_setr_epi8, _mm256_shuffle_epi8, _mm256_xor_si256,
    },
};

use crate::{
    scalar,
    types::{
        BBox, BitGrid256, DijkstraCostSoA, DijkstraScratchSoA, ScentBox32, SignalCostSoA,
        SignalStateSoA, CONE_LUT, SHADOWCAST_RADIUS,
    },
};

/// Returns `true` when the CPU supports all instructions used by this module.
pub(crate) fn detected() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("bmi1")
        && std::arch::is_x86_feature_detected!("bmi2")
        && std::arch::is_x86_feature_detected!("popcnt")
        && std::arch::is_x86_feature_detected!("lzcnt")
}

/// Safe public entry point for `[TIER-1.1]` branchless single-ray Bresenham LOS.
pub(crate) fn los_ray(opaque: &BitGrid256, from: [u16; 2], to: [u16; 2]) -> bool {
    opaque.assert_bounds();
    assert!(from[0] < opaque.width && from[1] < opaque.height);
    assert!(to[0] < opaque.width && to[1] < opaque.height);
    // Safety: caller verified `detected()`; bounds assertions guarantee in-bounds row/word reads.
    unsafe { los_ray_bmi2(opaque, from, to) }
}

/// Branchless single-ray Bresenham LOS matching `geometry::Point::line_to`.
#[target_feature(enable = "bmi2")]
unsafe fn los_ray_bmi2(opaque: &BitGrid256, from: [u16; 2], to: [u16; 2]) -> bool {
    let (x, y) = (i32::from(from[0]), i32::from(from[1]));
    let (dx_raw, dy_raw) = (i32::from(to[0]) - x, i32::from(to[1]) - y);
    let (sx, sy) = (dx_raw.signum(), dy_raw.signum());
    let (dx, dy) = (dx_raw.abs(), dy_raw.abs());
    let steps = dx.max(dy) - 1;
    if steps <= 0 {
        return true;
    }
    #[repr(C)]
    struct LosArgs {
        rows: *const [u64; 4],
        sx: i32,
        sy: i32,
        bx: i32,
        by: i32,
        maj: i32,
        min: i32,
        deq: i32,
    }
    let args = LosArgs {
        rows: opaque.rows.as_ptr(),
        sx,
        sy,
        bx: if dx >= dy { sx } else { 0 },
        by: if dy >= dx { sy } else { 0 },
        maj: dx.max(dy),
        min: dx.min(dy),
        deq: i32::from(dx == dy),
    };
    let mut clear: u8;
    // Safety: `from` and `to` lie in `0..256`, and Bresenham steps stay between endpoints.
    unsafe {
        asm!(
            "mov    {clear}, 1",
            "xor    r8d, r8d",
            "2:",
            "mov    r9d, dword ptr [{a} + 16]",     // bx
            "mov    r10d, dword ptr [{a} + 20]",    // by
            "xor    r11d, r11d",
            "cmp    dword ptr [{a} + 32], 0",       // deq
            "jg     3f",
            "test   r8d, r8d",
            "cmovg  r9d, dword ptr [{a} + 8]",      // sx
            "cmovg  r10d, dword ptr [{a} + 12]",    // sy
            "cmovg  r11d, dword ptr [{a} + 24]",    // maj
            "3:",
            "add    {x:e}, r9d",
            "add    {y:e}, r10d",
            "sub    r8d, r11d",
            "add    r8d, dword ptr [{a} + 28]",     // min
            "movsxd r9, {y:e}",
            "shl    r9, 5",
            "add    r9, qword ptr [{a} + 0]",       // rows
            "mov    r10d, {x:e}",
            "shr    r10d, 6",
            "mov    r11, qword ptr [r9 + r10*8]",
            "bt     r11, {x:r}",
            "jc     4f",
            "dec    {cnt:e}",
            "jnz    2b",
            "jmp    5f",
            "4:",
            "xor    {clear}, {clear}",
            "5:",
            a = in(reg) &args,
            x = inout(reg) x => _,
            y = inout(reg) y => _,
            cnt = inout(reg) steps => _,
            clear = out(reg_byte) clear,
            out("r8") _,
            out("r9") _,
            out("r10") _,
            out("r11") _,
            options(nostack, readonly),
        );
    }
    clear != 0
}

/// Safe public entry point for `[TIER-1.1]` 8-ray AVX2 batch Bresenham FOV.
pub(crate) fn fov_bresenham_box(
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
        let mut x = x0;
        while x1.saturating_sub(x) >= 7 {
            // Safety: caller verified `detected()`; all 8 endpoints lie in `0..opaque.width`.
            let mask = unsafe { los_batch8_avx2(opaque, origin, x, y) };
            for lane in 0..8_u16 {
                if (mask & (1_u8 << lane)) != 0 {
                    visible.set(x + lane, y, true);
                }
            }
            x += 8;
        }
        while x <= x1 {
            // Safety: caller verified `detected()`; endpoint lies in bounds.
            if unsafe { los_ray_bmi2(opaque, origin, [x, y]) } {
                visible.set(x, y, true);
            }
            x += 1;
        }
    }
}

/// Per-lane parameter block for [`los_batch8_avx2`].
#[repr(C, align(32))]
struct RayBatch8 {
    x: [i32; 8],
    y: [i32; 8],
    err: [i32; 8],
    rem: [i32; 8],
    sx: [i32; 8],
    sy: [i32; 8],
    bx: [i32; 8],
    by: [i32; 8],
    maj: [i32; 8],
    min: [i32; 8],
    deq: [i32; 8],
    active: [i32; 8],
    clear: [i32; 8],
}

/// March 8 horizontally adjacent Bresenham rays in parallel using AVX2
/// `vpgatherdd` + `vpsrlvd` + `vptest` early exit inside `core::arch::asm!`.
#[target_feature(enable = "avx2,bmi2")]
unsafe fn los_batch8_avx2(opaque: &BitGrid256, origin: [u16; 2], x_start: u16, to_y: u16) -> u8 {
    let ox = i32::from(origin[0]);
    let oy = i32::from(origin[1]);
    let ty = i32::from(to_y);
    let mut b = RayBatch8 {
        x: [ox; 8],
        y: [oy; 8],
        err: [0; 8],
        rem: [0; 8],
        sx: [0; 8],
        sy: [0; 8],
        bx: [0; 8],
        by: [0; 8],
        maj: [0; 8],
        min: [0; 8],
        deq: [0; 8],
        active: [0; 8],
        clear: [-1; 8],
    };
    let mut any_active = false;
    for lane in 0..8 {
        let tx = i32::from(x_start) + lane as i32;
        let dx_raw = tx - ox;
        let dy_raw = ty - oy;
        let dx = dx_raw.abs();
        let dy = dy_raw.abs();
        let steps = dx.max(dy) - 1;
        if steps > 0 {
            let sx = dx_raw.signum();
            let sy = dy_raw.signum();
            b.rem[lane] = steps;
            b.sx[lane] = sx;
            b.sy[lane] = sy;
            b.bx[lane] = if dx >= dy { sx } else { 0 };
            b.by[lane] = if dy >= dx { sy } else { 0 };
            b.maj[lane] = dx.max(dy);
            b.min[lane] = dx.min(dy);
            b.deq[lane] = if dx == dy { -1 } else { 0 };
            b.active[lane] = -1;
            any_active = true;
        }
    }
    if !any_active {
        return 0xFF;
    }
    let mask_i32: i32;
    // Safety: all active lanes stay within `[0, 256)` on both axes, and inactive
    // lanes keep `(x, y) = (ox, oy)` inside bounds with gather mask = 0.
    unsafe {
        asm!(
            "vmovdqa  ymm0, ymmword ptr [{b} + 0]",    // x
            "vmovdqa  ymm1, ymmword ptr [{b} + 32]",   // y
            "vmovdqa  ymm2, ymmword ptr [{b} + 64]",   // err
            "vmovdqa  ymm3, ymmword ptr [{b} + 96]",   // rem
            "vmovdqa  ymm4, ymmword ptr [{b} + 352]",  // active (-1 / 0)
            "vmovdqa  ymm5, ymmword ptr [{b} + 384]",  // clear (-1 / 0)
            "vmovdqa  ymm6, ymmword ptr [{b} + 320]",  // deq (-1 / 0)
            "vpxor    ymm13, ymm13, ymm13",            // zero
            "vpbroadcastd ymm15, dword ptr [{c31}]",   // 31
            "2:",
            "vptest   ymm4, ymm4",
            "jz       3f",
            // advance_both = deq | (err > 0)
            "vpcmpgtd ymm7, ymm2, ymm13",
            "vpor     ymm7, ymm7, ymm6",
            // step_x = blend(bx, sx, advance_both)
            "vmovdqa  ymm8, ymmword ptr [{b} + 192]",  // bx
            "vblendvps ymm8, ymm8, ymmword ptr [{b} + 128], ymm7",
            "vpand    ymm8, ymm8, ymm4",
            "vpaddd   ymm0, ymm0, ymm8",
            // step_y = blend(by, sy, advance_both)
            "vmovdqa  ymm8, ymmword ptr [{b} + 224]",  // by
            "vblendvps ymm8, ymm8, ymmword ptr [{b} + 160], ymm7",
            "vpand    ymm8, ymm8, ymm4",
            "vpaddd   ymm1, ymm1, ymm8",
            // err += (min - (advance_both & maj)) if active
            "vpand    ymm8, ymm7, ymmword ptr [{b} + 256]", // maj
            "vmovdqa  ymm9, ymmword ptr [{b} + 288]",       // min
            "vpsubd   ymm9, ymm9, ymm8",
            "vpand    ymm9, ymm9, ymm4",
            "vpaddd   ymm2, ymm2, ymm9",
            // u32 word index = (y << 3) | (x >> 5)
            "vpslld   ymm8, ymm1, 3",
            "vpsrld   ymm9, ymm0, 5",
            "vpor     ymm8, ymm8, ymm9",
            // vpgatherdd requires distinct dst (ymm10), idx (ymm8), mask (ymm11)
            "vpxor    ymm10, ymm10, ymm10",
            "vmovdqa  ymm11, ymm4",
            "vpgatherdd ymm10, [{rows} + ymm8*4], ymm11",
            // bit = (word >> (x & 31)) & 1
            "vpand    ymm9, ymm0, ymm15",
            "vpsrlvd  ymm10, ymm10, ymm9",
            "vpslld   ymm10, ymm10, 31",
            "vpsrad   ymm10, ymm10, 31",               // -1 iff opaque hit
            "vpand    ymm10, ymm10, ymm4",
            // clear &= !hit; active &= !hit
            "vpandn   ymm5, ymm10, ymm5",
            "vpandn   ymm4, ymm10, ymm4",
            // rem = rem + active (-1 for active lanes); active &= (rem > 0)
            "vpaddd   ymm3, ymm3, ymm4",
            "vpcmpgtd ymm9, ymm3, ymm13",
            "vpand    ymm4, ymm4, ymm9",
            "jmp      2b",
            "3:",
            "vmovmskps {out:e}, ymm5",
            b = in(reg) &b,
            rows = in(reg) opaque.rows.as_ptr(),
            c31 = in(reg) &31_i32,
            out = out(reg) mask_i32,
            out("ymm0") _, out("ymm1") _, out("ymm2") _, out("ymm3") _,
            out("ymm4") _, out("ymm5") _, out("ymm6") _, out("ymm7") _,
            out("ymm8") _, out("ymm9") _, out("ymm10") _, out("ymm11") _,
            out("ymm13") _, out("ymm15") _,
            options(nostack, readonly),
        );
    }
    mask_i32 as u8
}

/// Safe public entry point for `[TIER-1.2]` 64-bit register-resident shadowcast.
pub(crate) fn fov_shadowcast60(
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
        let opq = scalar::extract_octant(opaque, origin, rad, octant);
        let mut vis = [0_u64; SHADOWCAST_RADIUS + 1];
        // Safety: caller verified `detected()`, and `rad <= 60` matches `[u64; 61]` / `CONE_LUT`.
        unsafe { shadowcast_octant60_bmi1(&opq, &mut vis, rad as u32) };
        scalar::scatter_octant(visible, origin, rad, octant, &vis);
    }
}

/// Single-octant 64-bit horizon bitboard shadowcast in `core::arch::asm!`.
///
/// Exact bit-for-bit match to `scalar::shadowcast_octant60`.
#[target_feature(enable = "bmi1,bmi2")]
unsafe fn shadowcast_octant60_bmi1(
    opaque_oct: &[u64; SHADOWCAST_RADIUS + 1],
    vis_oct: &mut [u64; SHADOWCAST_RADIUS + 1],
    radius: u32,
) {
    vis_oct[0] = 1;
    if radius == 0 {
        return;
    }
    // Safety: `radius in 1..=60`, so `lut_base + c < OCTANT_LUT_LEN` and row `< 61`.
    #[repr(C)]
    struct ShadowArgs {
        opq: *const u64,
        vis: *mut u64,
        cones: *const u64,
        bins: *const u8,
        rad: u32,
    }
    let args = ShadowArgs {
        opq: opaque_oct.as_ptr(),
        vis: vis_oct.as_mut_ptr(),
        cones: CONE_LUT.cones.as_ptr(),
        bins: CONE_LUT.bins.as_ptr(),
        rad: radius,
    };
    unsafe {
        asm!(
            "mov    r8, -1",                           // horizon = u64::MAX
            "mov    r9d, 1",                           // lut_base = 1
            "mov    ecx, 1",                           // r = 1
            "2:",
            "test   r8, r8",
            "jz     6f",                               // entire octant shadowed
            "mov    r12, r8",                          // new_horizon = horizon
            "xor    r10, r10",                         // vis_row = 0
            "mov    r11, qword ptr [{a} + 0]",         // opq ptr
            "mov    r13, qword ptr [r11 + rcx*8]",     // opq_row
            // Fast path: horizon == u64::MAX and opq_row == 0 -> all r+1 tiles visible.
            "cmp    r8, -1",
            "jne    3f",
            "test   r13, r13",
            "jnz    3f",
            "lea    eax, [ecx + 1]",
            "mov    r10, -1",
            "bzhi   r10, r10, rax",
            "jmp    5f",
            "3:",
            "xor    r14d, r14d",                       // c = 0
            "4:",
            "lea    rax, [r9 + r14]",                  // idx = lut_base + c
            "mov    r11, qword ptr [{a} + 24]",        // bins ptr
            "movzx  edx, byte ptr [r11 + rax]",        // bin = bins[idx]
            "bt     r8, rdx",                          // visible iff horizon bit set
            "jnc    7f",
            "bts    r10, r14",                         // vis_row |= 1 << c
            "bt     r13, r14",                         // opaque blocker?
            "jnc    7f",
            "mov    r11, qword ptr [{a} + 16]",        // cones ptr
            "mov    rax, qword ptr [r11 + rax*8]",
            "andn   r12, rax, r12",                    // new_horizon &= !cone
            "7:",
            "inc    r14d",
            "cmp    r14d, ecx",
            "jbe    4b",
            "5:",
            "mov    r11, qword ptr [{a} + 8]",         // vis ptr
            "mov    qword ptr [r11 + rcx*8], r10",
            "mov    r8, r12",
            "inc    ecx",
            "add    r9d, ecx",                         // lut_base += r_new
            "cmp    ecx, dword ptr [{a} + 32]",
            "jbe    2b",
            "jmp    8f",
            "6:",
            "mov    r11, qword ptr [{a} + 8]",         // vis ptr
            "mov    qword ptr [r11 + rcx*8], 0",
            "inc    ecx",
            "cmp    ecx, dword ptr [{a} + 32]",
            "jbe    6b",
            "8:",
            a = in(reg) &args,
            out("rax") _,
            out("rcx") _,
            out("rdx") _,
            out("r8") _,
            out("r9") _,
            out("r10") _,
            out("r11") _,
            out("r12") _,
            out("r13") _,
            out("r14") _,
            options(nostack),
        );
    }
}

/// Safe public entry point for `[TIER-1.3]` `ScentBox32` sliding-window AVX2 stencil.
pub(crate) fn spread_scent_box32(box32: &mut ScentBox32) -> u32 {
    assert!(usize::from(box32.active_rows) <= 30);
    if box32.active_rows == 0 {
        return 0;
    }
    let mut sweeps = 0_u32;
    loop {
        let forward = sweeps & 1 == 0;
        // Safety: caller verified `detected()`; `ScentBox32` is 32B-aligned and `active_rows in 1..=30`.
        let changed = unsafe { scent_sweep_box32_avx2(box32, forward) };
        sweeps += 1;
        if !changed {
            return sweeps;
        }
    }
}

/// One Gauss-Seidel sliding-window AVX2 sweep over `ScentBox32` (`forward` = top-to-bottom,
/// `!forward` = bottom-to-top) inside `core::arch::asm!`.
#[target_feature(enable = "avx2")]
unsafe fn scent_sweep_box32_avx2(box32: &mut ScentBox32, forward: bool) -> bool {
    let rows = i32::from(box32.active_rows);
    let (start_off, step): (isize, isize) = if forward {
        (32, 32)
    } else {
        (rows as isize * 32, -32)
    };
    let mut nz: u8;
    // Safety: `ScentBox32` has 32x32B aligned rows; interior indices are `1..=rows` so
    // `offset - 32 >= 0` and `offset + 32 <= 31 * 32` always stay in bounds.
    unsafe {
        asm!(
            "vpxor      ymm6, ymm6, ymm6",
            "vmovdqa    ymm13, ymmword ptr [{im}]",
            "mov        r8, {st}",
            "sub        r8, {step}",
            "vmovdqa    ymm0, ymmword ptr [r8]",
            "vmovdqa    ymm1, ymmword ptr [{st}]",
            "mov        r8, {ps}",
            "sub        r8, {step}",
            "vmovdqa    ymm3, ymmword ptr [r8]",
            "vmovdqa    ymm4, ymmword ptr [{ps}]",
            "2:",
            "mov        r8, {st}",
            "add        r8, {step}",
            "vmovdqa    ymm2, ymmword ptr [r8]",
            "mov        r9, {ps}",
            "add        r9, {step}",
            "vmovdqa    ymm5, ymmword ptr [r9]",
            // pass_curr WEST (x-1) -> ymm7, EAST (x+1) -> ymm8
            "vperm2i128 ymm11, ymm4, ymm4, 0x08",
            "vpalignr   ymm7,  ymm4, ymm11, 15",
            "vperm2i128 ymm12, ymm4, ymm4, 0x81",
            "vpalignr   ymm8,  ymm12, ymm4, 1",
            // Row ABOVE: N, NW & (p_above | p_west), NE & (p_above | p_east)
            "vperm2i128 ymm11, ymm0, ymm0, 0x08",
            "vpalignr   ymm9,  ymm0, ymm11, 15",
            "vpor       ymm11, ymm3, ymm7",
            "vpand      ymm9,  ymm9, ymm11",
            "vpmaxub    ymm10, ymm0, ymm9",
            "vperm2i128 ymm12, ymm0, ymm0, 0x81",
            "vpalignr   ymm9,  ymm12, ymm0, 1",
            "vpor       ymm12, ymm3, ymm8",
            "vpand      ymm9,  ymm9, ymm12",
            "vpmaxub    ymm10, ymm10, ymm9",
            // Row CURR: W, E
            "vperm2i128 ymm11, ymm1, ymm1, 0x08",
            "vpalignr   ymm9,  ymm1, ymm11, 15",
            "vpmaxub    ymm10, ymm10, ymm9",
            "vperm2i128 ymm12, ymm1, ymm1, 0x81",
            "vpalignr   ymm9,  ymm12, ymm1, 1",
            "vpmaxub    ymm10, ymm10, ymm9",
            // Row BELOW: S, SW & (p_below | p_west), SE & (p_below | p_east)
            "vpmaxub    ymm10, ymm10, ymm2",
            "vperm2i128 ymm11, ymm2, ymm2, 0x08",
            "vpalignr   ymm9,  ymm2, ymm11, 15",
            "vpor       ymm11, ymm5, ymm7",
            "vpand      ymm9,  ymm9, ymm11",
            "vpmaxub    ymm10, ymm10, ymm9",
            "vperm2i128 ymm12, ymm2, ymm2, 0x81",
            "vpalignr   ymm9,  ymm12, ymm2, 1",
            "vpor       ymm12, ymm5, ymm8",
            "vpand      ymm9,  ymm9, ymm12",
            "vpmaxub    ymm10, ymm10, ymm9",
            // Saturating subtract destination loss, monotonic max with old curr.
            "vpsubusb   ymm10, ymm10, ymmword ptr [{ls}]",
            "vpmaxub    ymm10, ymm10, ymm1",
            // Preserve sentinel border columns 0 and 31 unchanged.
            "vpblendvb  ymm10, ymm1, ymm10, ymm13",
            "vpxor      ymm11, ymm10, ymm1",
            "vpor       ymm6,  ymm6,  ymm11",
            "vmovdqa    ymmword ptr [{st}], ymm10",
            // Gauss-Seidel slide: updated curr becomes next row's above.
            "vmovdqa    ymm0, ymm10",
            "vmovdqa    ymm1, ymm2",
            "vmovdqa    ymm3, ymm4",
            "vmovdqa    ymm4, ymm5",
            "mov        {st}, r8",
            "mov        {ps}, r9",
            "add        {ls}, {step}",
            "dec        ecx",
            "jnz        2b",
            "vptest     ymm6, ymm6",
            "setnz      {nz}",
            st = inout(reg) box32.state.as_mut_ptr().cast::<u8>().offset(start_off) => _,
            ls = inout(reg) box32.loss.as_ptr().cast::<u8>().offset(start_off) => _,
            ps = inout(reg) box32.pass.as_ptr().cast::<u8>().offset(start_off) => _,
            im = in(reg) INTERIOR_COL_MASK.0.as_ptr(),
            step = in(reg) step,
            inout("ecx") rows => _,
            nz = out(reg_byte) nz,
            out("r8") _,
            out("r9") _,
            out("ymm0") _, out("ymm1") _, out("ymm2") _, out("ymm3") _,
            out("ymm4") _, out("ymm5") _, out("ymm6") _, out("ymm7") _,
            out("ymm8") _, out("ymm9") _, out("ymm10") _, out("ymm11") _, out("ymm12") _,
            out("ymm13") _,
            options(nostack),
        );
    }
    nz != 0
}

#[repr(C, align(32))]
struct Mask32([u8; 32]);

static INTERIOR_COL_MASK: Mask32 = Mask32([
    0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
]);

/// General monotonic 8-neighbor signal spread (`Scent` or `Sound`) using AVX2
/// on interior 32-byte spans and scalar edges.
pub(crate) fn spread_signal(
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
        for step in 0..(y1 - y0) {
            let y = if forward { y0 + step } else { y1 - 1 - step };
            let row = y * w;
            row_buf.copy_from_slice(&state.values[row..row + w]);
            let mut x = x0;
            // Fast 32-byte interior spans where all 8 neighbors stay inside the grid.
            if y > 0 && y + 1 < h {
                let inner_start = x0.max(1);
                let inner_end = x1.min(w.saturating_sub(1));
                while x < inner_start && x < x1 {
                    changed |=
                        update_signal_cell(costs, &row_buf, state, w, h, x, y, seal_diagonals);
                    x += 1;
                }
                while x + 32 <= inner_end {
                    // Safety: caller verified `detected()`; `1 <= x`, `x + 32 <= w - 1`, `1 <= y < h - 1`,
                    // so every `y-1/y/y+1` and `x-1..x+33` access is strictly inside `0..len`/`0..w`.
                    changed |= unsafe {
                        update_signal_span32_avx2(costs, &row_buf, state, w, x, y, seal_diagonals)
                    };
                    x += 32;
                }
            }
            while x < x1 {
                changed |= update_signal_cell(costs, &row_buf, state, w, h, x, y, seal_diagonals);
                x += 1;
            }
        }
        sweeps += 1;
        if !changed {
            return sweeps;
        }
    }
    sweeps
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn update_signal_cell(
    costs: &SignalCostSoA,
    row_buf: &[u8],
    state: &mut SignalStateSoA,
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    seal_diagonals: bool,
) -> bool {
    let idx = y * w + x;
    let curr = row_buf[x];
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
        .saturating_sub(costs.card_loss[idx])
        .max(diag_best.saturating_sub(costs.diag_loss[idx]))
        .max(curr);
    if next != curr {
        state.values[idx] = next;
        true
    } else {
        false
    }
}

/// Update 32 interior cells `(x..x+32, y)` reading horizontal neighbors from
/// `row_buf` (exact row-Jacobi) while writing to `state.values`.
#[target_feature(enable = "avx2")]
unsafe fn update_signal_span32_avx2(
    costs: &SignalCostSoA,
    row_buf: &[u8],
    state: &mut SignalStateSoA,
    w: usize,
    x: usize,
    y: usize,
    seal_diagonals: bool,
) -> bool {
    #[repr(C)]
    struct SpanArgs {
        st_up: *const u8,
        st_dn: *const u8,
        row_cur: *const u8,
        st_out: *mut u8,
        ps_up: *const u8,
        ps_cur: *const u8,
        ps_dn: *const u8,
        card_ls: *const u8,
        diag_ls: *const u8,
    }
    let idx = y * w + x;
    let st = state.values.as_mut_ptr();
    let ps = costs.pass.as_ptr();
    // Safety: caller guarantees `x >= 1`, `x + 32 <= w - 1`, `y >= 1`, `y + 1 < h`,
    // so every pointer offset stays strictly within its allocation.
    let args = unsafe {
        SpanArgs {
            st_up: st.add(idx - w),
            st_dn: st.add(idx + w),
            row_cur: row_buf.as_ptr().add(x),
            st_out: st.add(idx),
            ps_up: ps.add(idx - w),
            ps_cur: ps.add(idx),
            ps_dn: ps.add(idx + w),
            card_ls: costs.card_loss.as_ptr().add(idx),
            diag_ls: costs.diag_loss.as_ptr().add(idx),
        }
    };
    let seal = u8::from(seal_diagonals);
    let mut changed: u8;
    // Safety: caller guarantees `x >= 1`, `x + 32 <= w - 1`, `y >= 1`, `y + 1 < h`,
    // so all 32-byte windows around `idx - w`, `idx`, `idx + w`, and `row_buf[x]` are in bounds.
    unsafe {
        asm!(
            "mov     r8,  qword ptr [{a} + 0]",     // st_up
            "mov     r9,  qword ptr [{a} + 8]",     // st_dn
            "mov     r10, qword ptr [{a} + 16]",    // row_cur
            "vmovdqu ymm0, ymmword ptr [r8]",
            "vmovdqu ymm1, ymmword ptr [r10]",
            "vmovdqu ymm2, ymmword ptr [r9]",
            // Cardinal max: N, S, W, E (W/E from row snapshot)
            "vpmaxub ymm3, ymm0, ymm2",
            "vpmaxub ymm3, ymm3, ymmword ptr [r10 - 1]",
            "vpmaxub ymm3, ymm3, ymmword ptr [r10 + 1]",
            // Diagonal candidates: NW, NE, SW, SE
            "test {seal}, {seal}",
            "jz 2f",
            "mov     r10, qword ptr [{a} + 32]",    // ps_up
            "mov     r11, qword ptr [{a} + 48]",    // ps_dn
            "vmovdqu ymm6, ymmword ptr [r10]",
            "vmovdqu ymm7, ymmword ptr [r11]",
            "mov     r10, qword ptr [{a} + 40]",    // ps_cur
            "vmovdqu ymm8, ymmword ptr [r10 - 1]",
            "vmovdqu ymm9, ymmword ptr [r10 + 1]",
            "vpor    ymm10, ymm6, ymm8",
            "vpand   ymm4, ymm10, ymmword ptr [r8 - 1]",
            "vpor    ymm10, ymm6, ymm9",
            "vpand   ymm5, ymm10, ymmword ptr [r8 + 1]",
            "vpmaxub ymm4, ymm4, ymm5",
            "vpor    ymm10, ymm7, ymm8",
            "vpand   ymm5, ymm10, ymmword ptr [r9 - 1]",
            "vpmaxub ymm4, ymm4, ymm5",
            "vpor    ymm10, ymm7, ymm9",
            "vpand   ymm5, ymm10, ymmword ptr [r9 + 1]",
            "vpmaxub ymm4, ymm4, ymm5",
            "jmp 3f",
            "2:",
            "vmovdqu ymm4, ymmword ptr [r8 - 1]",
            "vpmaxub ymm4, ymm4, ymmword ptr [r8 + 1]",
            "vpmaxub ymm4, ymm4, ymmword ptr [r9 - 1]",
            "vpmaxub ymm4, ymm4, ymmword ptr [r9 + 1]",
            "3:",
            "mov      r8, qword ptr [{a} + 56]",    // card_ls
            "mov      r9, qword ptr [{a} + 64]",    // diag_ls
            "mov      r10, qword ptr [{a} + 24]",   // st_out
            "vpsubusb ymm3, ymm3, ymmword ptr [r8]",
            "vpsubusb ymm4, ymm4, ymmword ptr [r9]",
            "vpmaxub  ymm3, ymm3, ymm4",
            "vpmaxub  ymm3, ymm3, ymm1",
            "vpxor    ymm5, ymm3, ymm1",
            "vmovdqu  ymmword ptr [r10], ymm3",
            "vptest   ymm5, ymm5",
            "setnz    {changed}",
            a = in(reg) &args,
            seal = in(reg_byte) seal,
            changed = out(reg_byte) changed,
            out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            out("ymm0") _, out("ymm1") _, out("ymm2") _, out("ymm3") _, out("ymm4") _,
            out("ymm5") _, out("ymm6") _, out("ymm7") _, out("ymm8") _, out("ymm9") _,
            out("ymm10") _,
            options(nostack),
        );
    }
    changed != 0
}

/// Safe public entry point for `[TIER-1.4]` radix-heap + AVX2 8-neighbor Dijkstra.
pub(crate) fn dijkstra_grid(
    costs: &DijkstraCostSoA,
    scratch: &mut DijkstraScratchSoA,
    origin: [u16; 2],
    goal: [u16; 2],
    limit: u32,
) -> bool {
    let w = costs.width;
    let h = costs.height;
    assert!(origin[0] >= 1 && origin[0] <= w && origin[1] >= 1 && origin[1] <= h);
    assert!(goal[0] >= 1 && goal[0] <= w && goal[1] >= 1 && goal[1] <= h);
    // Safety: caller verified `detected()`; origin and goal are validated inside `1..=w, 1..=h`.
    unsafe { dijkstra_grid_avx2(costs, scratch, origin, goal, limit) }
}

/// Unsigned `a < b` mask across 8 `u32` lanes using signed AVX2 compare.
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn cmplt_epu32(a: __m256i, b: __m256i) -> __m256i {
    // Safety: caller verified AVX2 via `detected()` / `#[target_feature(enable = "avx2")]`.
    unsafe {
        let sign = _mm256_set1_epi32(i32::MIN);
        _mm256_cmpgt_epi32(_mm256_xor_si256(b, sign), _mm256_xor_si256(a, sign))
    }
}

/// Reverse Dijkstra using an exact 33-bucket monotone radix heap (`u32` keys)
/// and AVX2 8-neighbor relaxation.
#[target_feature(enable = "avx2,bmi1,lzcnt")]
unsafe fn dijkstra_grid_avx2(
    costs: &DijkstraCostSoA,
    scratch: &mut DijkstraScratchSoA,
    origin: [u16; 2],
    goal: [u16; 2],
    limit: u32,
) -> bool {
    let w = usize::from(costs.width);
    let h = usize::from(costs.height);
    let (ox, oy) = (usize::from(origin[0]), usize::from(origin[1]));
    let (gx, gy) = (usize::from(goal[0]), usize::from(goal[1]));

    scratch.reset(costs.width, costs.height);
    scratch.best[gy][gx] = 0;

    // 33-bucket monotone radix heap: bucket(k) = 32 - (k ^ last_pop).leading_zeros() (0 if equal).
    let mut buckets: [Vec<(u32, u16, u16)>; 33] = core::array::from_fn(|_| Vec::new());
    let mut non_empty: u64 = 1;
    let mut last_pop = 0_u32;
    buckets[0].push((0, goal[0], goal[1]));

    // Safety: caller verified AVX2 via `detected()` / `#[target_feature]`.
    let (mult, all_max, v_limit, v_one) = unsafe {
        (
            _mm256_setr_epi32(50, 75, 50, 75, 50, 75, 50, 75),
            _mm256_set1_epi32(-1),
            _mm256_set1_epi32(limit as i32),
            _mm256_set1_epi32(1),
        )
    };
    let v_in_bounds_base = [
        (0_i32, -1_i32),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];

    while non_empty != 0 {
        let b_idx = non_empty.trailing_zeros() as usize;
        if b_idx != 0 {
            let min_key = buckets[b_idx].iter().map(|&(k, _, _)| k).min().unwrap_or(0);
            last_pop = min_key;
            let pulled = core::mem::take(&mut buckets[b_idx]);
            non_empty &= !(1_u64 << b_idx);
            for (k, x, y) in pulled {
                let nb = 32 - (k ^ last_pop).leading_zeros() as usize;
                buckets[nb].push((k, x, y));
                non_empty |= 1_u64 << nb;
            }
        }
        let Some((sum, xu, yu)) = buckets[0].pop() else {
            non_empty &= !1_u64;
            continue;
        };
        if buckets[0].is_empty() {
            non_empty &= !1_u64;
        }
        let xi = usize::from(xu);
        let yi = usize::from(yu);
        if sum > scratch.best[yi][xi] {
            continue;
        }
        if xi == ox && yi == oy {
            break;
        }
        let extra = costs.enter_extra[yi][xi];
        if extra == u32::MAX {
            continue;
        }
        let base = sum.saturating_add(extra);
        // Safety: all intrinsics are AVX2-enabled by `#[target_feature]`, and the
        // 1-tile border keeps neighbor reads strictly within bounds.
        let (v_total, mut mask) = unsafe {
            let v_base = _mm256_set1_epi32(base as i32);
            // Gather 8 neighbor move_costs and best values (1-tile border keeps reads in bounds).
            let mc = _mm256_setr_epi32(
                i32::from(costs.move_cost[yi - 1][xi]),
                i32::from(costs.move_cost[yi - 1][xi + 1]),
                i32::from(costs.move_cost[yi][xi + 1]),
                i32::from(costs.move_cost[yi + 1][xi + 1]),
                i32::from(costs.move_cost[yi + 1][xi]),
                i32::from(costs.move_cost[yi + 1][xi - 1]),
                i32::from(costs.move_cost[yi][xi - 1]),
                i32::from(costs.move_cost[yi - 1][xi - 1]),
            );
            let old_best = _mm256_setr_epi32(
                scratch.best[yi - 1][xi] as i32,
                scratch.best[yi - 1][xi + 1] as i32,
                scratch.best[yi][xi + 1] as i32,
                scratch.best[yi + 1][xi + 1] as i32,
                scratch.best[yi + 1][xi] as i32,
                scratch.best[yi + 1][xi - 1] as i32,
                scratch.best[yi][xi - 1] as i32,
                scratch.best[yi - 1][xi - 1] as i32,
            );
            let v_step = core::arch::x86_64::_mm256_mullo_epi32(mc, mult);
            let raw_sum = _mm256_add_epi32(v_base, v_step);
            let wrapped = cmplt_epu32(raw_sum, v_base);
            let v_tot = _mm256_blendv_epi8(raw_sum, all_max, wrapped);
            let le_limit = if limit == u32::MAX {
                all_max
            } else {
                cmplt_epu32(v_tot, _mm256_add_epi32(v_limit, v_one))
            };
            let better = cmplt_epu32(v_tot, old_best);
            let ok = _mm256_and_si256(le_limit, better);
            let m = _mm256_movemask_ps(core::arch::x86_64::_mm256_castsi256_ps(ok)) as u32;
            (v_tot, m)
        };
        if mask != 0 {
            let mut totals = [0_u32; 8];
            // Safety: `totals` is 32 bytes aligned-unaligned store target.
            unsafe {
                core::arch::x86_64::_mm256_storeu_si256(totals.as_mut_ptr().cast(), v_total);
            }
            while mask != 0 {
                let dir = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let (dx, dy) = v_in_bounds_base[dir];
                let nx = (xi as isize + dx as isize) as usize;
                let ny = (yi as isize + dy as isize) as usize;
                if nx == 0 || ny == 0 || nx > w || ny > h {
                    continue;
                }
                let total = totals[dir];
                scratch.best[ny][nx] = total;
                let nb = if total == last_pop {
                    0
                } else {
                    32 - (total ^ last_pop).leading_zeros() as usize
                };
                buckets[nb].push((total, nx as u16, ny as u16));
                non_empty |= 1_u64 << nb;
            }
        }
    }
    scratch.top_mask = non_empty;
    scratch.best[oy][ox] != u32::MAX
}

/// Safe public entry point for `[TIER-1.5]` AVX2 JSON `plain` prefix scan.
pub(crate) fn scan_json_plain(text: &[u8]) -> usize {
    // Safety: caller verified `detected()`; unaligned 32-byte loads stay strictly within `text`.
    unsafe { scan_json_plain_avx2(text) }
}

#[target_feature(enable = "avx2,bmi1")]
unsafe fn scan_json_plain_avx2(text: &[u8]) -> usize {
    let mut at = 0_usize;
    let len = text.len();
    // Safety: caller verified AVX2 via `detected()` / `#[target_feature]`.
    let (v_ctrl, v_quote, v_slash) = unsafe {
        (
            _mm256_set1_epi8(0x1F),
            _mm256_set1_epi8(b'"' as i8),
            _mm256_set1_epi8(b'\\' as i8),
        )
    };
    while at + 32 <= len {
        // Safety: `at + 32 <= len`, so the unaligned load is in bounds.
        let mask = unsafe {
            let chunk = _mm256_loadu_si256(text.as_ptr().add(at).cast());
            let ctrl = _mm256_cmpeq_epi8(_mm256_max_epu8(chunk, v_ctrl), v_ctrl);
            let quote = _mm256_cmpeq_epi8(chunk, v_quote);
            let slash = _mm256_cmpeq_epi8(chunk, v_slash);
            let stop = _mm256_or_si256(_mm256_or_si256(ctrl, quote), slash);
            _mm256_movemask_epi8(stop) as u32
        };
        if mask != 0 {
            return at + mask.trailing_zeros() as usize;
        }
        at += 32;
    }
    at + scalar::scan_json_plain(&text[at..])
}

/// Safe public entry point for `[TIER-1.5]` AVX2 JSON whitespace skip.
pub(crate) fn skip_json_ws(text: &[u8]) -> usize {
    // Safety: caller verified `detected()`; unaligned 32-byte loads stay strictly within `text`.
    unsafe { skip_json_ws_avx2(text) }
}

#[target_feature(enable = "avx2,bmi1")]
unsafe fn skip_json_ws_avx2(text: &[u8]) -> usize {
    let mut at = 0_usize;
    let len = text.len();
    // Low-nibble LUT: 0->0x20 (' '), 9->0x09 ('\t'), 10->0x0A ('\n'), 13->0x0D ('\r').
    // Safety: caller verified AVX2 via `detected()` / `#[target_feature]`.
    let lut = unsafe {
        _mm256_setr_epi8(
            0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0x09, 0x0A, 0, 0, 0x0D, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0,
            0, 0x09, 0x0A, 0, 0, 0x0D, 0, 0,
        )
    };
    while at + 32 <= len {
        // Safety: `at + 32 <= len`, so the unaligned load is in bounds.
        let non_ws = unsafe {
            let chunk = _mm256_loadu_si256(text.as_ptr().add(at).cast());
            let expected = _mm256_shuffle_epi8(lut, chunk);
            let is_ws = _mm256_cmpeq_epi8(chunk, expected);
            !(_mm256_movemask_epi8(is_ws) as u32)
        };
        if non_ws != 0 {
            return at + non_ws.trailing_zeros() as usize;
        }
        at += 32;
    }
    at + scalar::skip_json_ws(&text[at..])
}
