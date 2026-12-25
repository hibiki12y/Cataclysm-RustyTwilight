//! Differential parity tests verifying that the active runtime-dispatched
//! backend matches `crt_kernel::scalar` bit-for-bit across deterministic PRNG
//! cases, unaligned tails, map borders, zero/max saturation, sealed diagonal
//! corners, and Korean UTF-8 JSON inputs.

use crt_kernel::{
    build_autodrive_bitboards, dijkstra_grid, footprint_clear, fov_bresenham_box, fov_shadowcast60,
    los_ray, rotate_heading, scalar, scan_json_plain, skip_json_ws, spread_scent_box32,
    spread_signal, BBox, BitGrid256, DijkstraCostSoA, DijkstraScratchSoA, ScentBox32,
    SignalCostSoA, SignalStateSoA,
};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

/// Checks `los_ray` against `scalar::los_ray` across 10,000+ deterministic
/// endpoints, borders, zero-length rays, and pillar/slit bitmaps.
#[test]
fn differential_los_ray_10k_cases() {
    let mut rng = Rng(0x1055_4A10);
    let mut grid = BitGrid256::new(132, 132);
    for map_idx in 0..10 {
        grid.clear();
        let density = [0_u64, 5, 15, 30, 50, 75, 95, 100, 20, 40][map_idx];
        for y in 0..grid.height {
            for x in 0..grid.width {
                if rng.below(100) < density {
                    grid.set(x, y, true);
                }
            }
        }
        for _ in 0..1_200 {
            let from = [rng.below(132) as u16, rng.below(132) as u16];
            let to = [rng.below(132) as u16, rng.below(132) as u16];
            assert_eq!(
                los_ray(&grid, from, to),
                scalar::los_ray(&grid, from, to),
                "backend={} map={map_idx} from={from:?} to={to:?}",
                crt_kernel::backend_name()
            );
        }
    }
    // Zero-length, adjacent, and diagonal border rays.
    for &(from, to) in &[
        ([0, 0], [0, 0]),
        ([0, 0], [1, 1]),
        ([0, 0], [131, 131]),
        ([131, 0], [0, 131]),
        ([60, 0], [60, 131]),
    ] {
        assert_eq!(los_ray(&grid, from, to), scalar::los_ray(&grid, from, to));
    }
}

/// Checks 8-ray AVX2 batch `fov_bresenham_box` against scalar across odd
/// widths, border origins, unaligned `< 8` tails, and dense/empty maps.
#[test]
fn differential_fov_bresenham_box() {
    let mut rng = Rng(0xF0B8_2560);
    for &(w, h, origin, radius, density) in &[
        (1, 1, [0, 0], 0, 100),
        (7, 5, [3, 2], 4, 25),
        (24, 24, [0, 0], 23, 20),
        (120, 120, [60, 60], 60, 12),
        (120, 120, [119, 119], 20, 30),
        (131, 97, [15, 80], 19, 0),
        (131, 97, [15, 80], 19, 100),
        (65, 65, [32, 32], 32, 18),
    ] {
        let mut opaque = BitGrid256::new(w, h);
        for y in 0..h {
            for x in 0..w {
                if rng.below(100) < density {
                    opaque.set(x, y, true);
                }
            }
        }
        let mut actual = BitGrid256::new(w, h);
        let mut expected = BitGrid256::new(w, h);
        fov_bresenham_box(&opaque, origin, radius, &mut actual);
        scalar::fov_bresenham_box(&opaque, origin, radius, &mut expected);
        assert_eq!(
            actual,
            expected,
            "backend={} w={w} h={h} origin={origin:?} radius={radius}",
            crt_kernel::backend_name()
        );
    }
}

/// Checks 8-octant BMI1 shadowcast against scalar across radius 0..=60,
/// map borders, open rooms, and pillar fields.
#[test]
fn differential_fov_shadowcast60() {
    let mut rng = Rng(0x5CAD_0060);
    for &(w, h, origin, radius, density) in &[
        (15, 15, [7, 7], 0, 50),
        (15, 15, [0, 0], 14, 20),
        (120, 120, [60, 60], 60, 0),
        (120, 120, [60, 60], 60, 100),
        (120, 120, [60, 60], 60, 10),
        (120, 120, [1, 118], 60, 15),
        (133, 129, [66, 64], 59, 25),
    ] {
        let mut opaque = BitGrid256::new(w, h);
        for y in 0..h {
            for x in 0..w {
                if rng.below(100) < density {
                    opaque.set(x, y, true);
                }
            }
        }
        let mut actual = BitGrid256::new(w, h);
        let mut expected = BitGrid256::new(w, h);
        fov_shadowcast60(&opaque, origin, radius, &mut actual);
        scalar::fov_shadowcast60(&opaque, origin, radius, &mut expected);
        assert_eq!(
            actual,
            expected,
            "backend={} w={w} h={h} origin={origin:?} radius={radius}",
            crt_kernel::backend_name()
        );
        assert!(actual.get(origin[0], origin[1]));
    }
}

/// Checks sliding-window AVX2 `spread_scent_box32` against scalar across
/// sealed diagonal corners, `REDUCE_SCENT`, zero/255 saturation, and 300 random boxes.
#[test]
fn differential_scent_box32() {
    let mut rng = Rng(0x5CE1_7B32);
    for case in 0..300 {
        let mut box_a = ScentBox32 {
            active_rows: (case % 31) as u8,
            ..Default::default()
        };
        for y in 1..=usize::from(box_a.active_rows) {
            for x in 1..=30 {
                let roll = rng.below(100);
                if roll < 30 {
                    box_a.loss[y][x] = 0xFF;
                    box_a.pass[y][x] = 0x00;
                } else if roll < 50 {
                    box_a.loss[y][x] = 52;
                    box_a.pass[y][x] = 0xFF;
                } else {
                    box_a.loss[y][x] = 26;
                    box_a.pass[y][x] = 0xFF;
                }
                if rng.below(100) < 6 {
                    box_a.state[y][x] = rng.below(256) as u8;
                }
            }
        }
        let mut box_b = box_a.clone();
        let sa = spread_scent_box32(&mut box_a);
        let sb = scalar::spread_scent_box32(&mut box_b);
        assert_eq!(sa, sb, "sweep count mismatch case={case}");
        assert_eq!(
            box_a,
            box_b,
            "backend={} case={case} sweeps=({sa},{sb})",
            crt_kernel::backend_name()
        );
    }

    // Explicit sealed diagonal corner must block scent leakage.
    let mut sealed = ScentBox32 {
        active_rows: 3,
        ..Default::default()
    };
    for y in 1..=3 {
        for x in 1..=3 {
            sealed.loss[y][x] = 26;
            sealed.pass[y][x] = 0xFF;
        }
    }
    sealed.loss[1][2] = 0xFF;
    sealed.pass[1][2] = 0x00;
    sealed.loss[2][1] = 0xFF;
    sealed.pass[2][1] = 0x00;
    sealed.state[1][1] = 255;
    let mut expected = sealed.clone();
    spread_scent_box32(&mut sealed);
    scalar::spread_scent_box32(&mut expected);
    assert_eq!(sealed, expected);
    assert_eq!(sealed.state[2][2], 0, "sealed corner must not leak");
}

/// Checks general `spread_signal` for both `Scent` (sealed diagonals) and
/// `Sound` (unsealed diagonals, distinct cardinal/diagonal losses, unaligned tails).
#[test]
fn differential_spread_signal() {
    let mut rng = Rng(0x516A_A100);
    for &(w, h, bbox, seal, max_sweeps) in &[
        (
            3,
            3,
            BBox {
                x0: 0,
                y0: 0,
                x1: 3,
                y1: 3,
            },
            true,
            64,
        ),
        (
            35,
            29,
            BBox {
                x0: 0,
                y0: 0,
                x1: 35,
                y1: 29,
            },
            true,
            64,
        ),
        (
            67,
            41,
            BBox {
                x0: 1,
                y0: 1,
                x1: 66,
                y1: 40,
            },
            false,
            64,
        ),
        (
            72,
            18,
            BBox {
                x0: 3,
                y0: 0,
                x1: 70,
                y1: 18,
            },
            true,
            64,
        ),
        (
            120,
            40,
            BBox {
                x0: 0,
                y0: 0,
                x1: 120,
                y1: 40,
            },
            false,
            64,
        ),
    ] {
        let mut costs = SignalCostSoA::new(w, h);
        let mut state_a = SignalStateSoA::new(w, h);
        for i in 0..(w * h) {
            let roll = rng.below(100);
            if seal {
                if roll < 30 {
                    costs.card_loss[i] = 255;
                    costs.diag_loss[i] = 255;
                    costs.pass[i] = 0;
                } else {
                    let l = if roll < 50 { 52 } else { 26 };
                    costs.card_loss[i] = l;
                    costs.diag_loss[i] = l;
                    costs.pass[i] = 0xFF;
                }
            } else {
                let obs = if roll < 20 {
                    24
                } else if roll < 35 {
                    10
                } else {
                    0
                };
                costs.card_loss[i] = obs + 3;
                costs.diag_loss[i] = obs + 4;
                costs.pass[i] = if obs == 0 { 0xFF } else { 0 };
            }
            if rng.below(100) < 5 {
                state_a.values[i] = rng.below(256) as u8;
            }
        }
        let mut state_b = state_a.clone();
        let sa = spread_signal(&costs, &mut state_a, bbox, max_sweeps, seal);
        let sb = scalar::spread_signal(&costs, &mut state_b, bbox, max_sweeps, seal);
        assert_eq!(sa, sb, "sweep count mismatch w={w} h={h} seal={seal}");
        assert_eq!(
            state_a,
            state_b,
            "backend={} w={w} h={h} seal={seal} sweeps=({sa},{sb})",
            crt_kernel::backend_name()
        );
    }

    // Single-source 120x40 Sound spread must match bit-for-bit on early max_sweeps too.
    let (w, h) = (120_usize, 40_usize);
    let mut costs = SignalCostSoA::new(w, h);
    costs.card_loss.fill(3);
    costs.diag_loss.fill(4);
    costs.pass.fill(0xFF);
    let bbox = BBox {
        x0: 0,
        y0: 0,
        x1: w as u16,
        y1: h as u16,
    };
    for max_sweeps in [1_u8, 2, 5, 64] {
        let mut a = SignalStateSoA::new(w, h);
        a.values[20 * w + 1] = 255;
        let mut b = a.clone();
        let sa = spread_signal(&costs, &mut a, bbox, max_sweeps, false);
        let sb = scalar::spread_signal(&costs, &mut b, bbox, max_sweeps, false);
        assert_eq!(sa, sb, "sound max_sweeps={max_sweeps}");
        assert_eq!(a, b, "sound max_sweeps={max_sweeps}");
    }
}

/// Checks radix-heap + AVX2 `dijkstra_grid` against scalar `BinaryHeap` across
/// randomized maps, arbitrary non-multiple-of-25 penalties, borders, and `u32::MAX` saturation.
#[test]
fn differential_dijkstra_grid() {
    let mut rng = Rng(0xD14C_574A);
    for case in 0..80 {
        let w = (2 + rng.below(40)) as u16;
        let h = (2 + rng.below(40)) as u16;
        let mut costs = DijkstraCostSoA::new(w, h);
        for y in 1..=usize::from(h) {
            for x in 1..=usize::from(w) {
                let roll = rng.below(100);
                if roll < 25 {
                    costs.enter_extra[y][x] = u32::MAX;
                    costs.move_cost[y][x] = 0;
                } else if case % 4 == 0 && roll < 30 {
                    // Exercise u32 saturation boundaries.
                    costs.enter_extra[y][x] = u32::MAX - 500;
                    costs.move_cost[y][x] = 20;
                } else {
                    costs.enter_extra[y][x] = if roll < 45 { rng.below(37) as u32 } else { 0 };
                    costs.move_cost[y][x] = (1 + rng.below(6)) as u16;
                }
            }
        }
        let origin = [
            (1 + rng.below(u64::from(w))) as u16,
            (1 + rng.below(u64::from(h))) as u16,
        ];
        let goal = [
            (1 + rng.below(u64::from(w))) as u16,
            (1 + rng.below(u64::from(h))) as u16,
        ];
        let limit = if case % 5 == 0 {
            u32::MAX
        } else {
            (50 + rng.below(5_000)) as u32
        };
        let mut actual = DijkstraScratchSoA::default();
        let mut expected = DijkstraScratchSoA::default();
        let ra = dijkstra_grid(&costs, &mut actual, origin, goal, limit);
        let rb = scalar::dijkstra_grid(&costs, &mut expected, origin, goal, limit);
        assert_eq!(
            ra, rb,
            "case={case} origin={origin:?} goal={goal:?} limit={limit}"
        );
        let (ox, oy) = (usize::from(origin[0]), usize::from(origin[1]));
        let dist = expected.best[oy][ox];
        assert_eq!(
            actual.best[oy][ox], dist,
            "origin distance mismatch case={case}"
        );
        for y in 0..=usize::from(h) + 1 {
            for x in 0..=usize::from(w) + 1 {
                let a = actual.best[y][x];
                let e = expected.best[y][x];
                if !ra || a < dist || e < dist {
                    assert_eq!(
                        a,
                        e,
                        "backend={} case={case} at=({x},{y}) dist={dist}",
                        crt_kernel::backend_name()
                    );
                }
            }
        }
    }
}

/// Checks AVX2 JSON `scan_json_plain` and `skip_json_ws` across every length
/// `0..129`, all alignment offsets `0..64`, control bytes, quotes/backslashes at
/// 16/32-byte lane boundaries, and multi-byte Korean UTF-8 strings.
#[test]
fn differential_json_scanners() {
    let mut rng = Rng(0x4A50_4E53);
    let korean = "한글 문자열 테스트 배터리? 🔋 완료".as_bytes();
    let mut buf = [b'a'; 200];
    buf[10..10 + korean.len()].copy_from_slice(korean);
    for offset in 0..64 {
        for len in 0..=129 {
            let slice = &buf[offset..offset + len];
            assert_eq!(scan_json_plain(slice), scalar::scan_json_plain(slice));
            assert_eq!(skip_json_ws(slice), scalar::skip_json_ws(slice));
        }
    }
    // Special stop bytes placed at every position across 0..128.
    for stop in (0_u8..=0x1F).chain(*b"\"\\") {
        for pos in 0..=128 {
            let mut s = vec![b'x'; 130];
            s[pos] = stop;
            assert_eq!(
                scan_json_plain(&s),
                scalar::scan_json_plain(&s),
                "stop={stop:#x} pos={pos}"
            );
        }
    }
    // 2,000 random whitespace prefix cases.
    let ws = *b" \t\n\r";
    let non_ws = [b'a', b'0', b'{', b'"', 0x00, 0x0B, 0x0C, 0x7F, 0x80, 0xED];
    for _ in 0..2_000 {
        let lead = rng.below(100) as usize;
        let tail = rng.below(40) as usize;
        let mut s = Vec::with_capacity(lead + tail);
        for _ in 0..lead {
            s.push(ws[rng.below(ws.len() as u64) as usize]);
        }
        for _ in 0..tail {
            s.push(non_ws[rng.below(non_ws.len() as u64) as usize]);
        }
        assert_eq!(skip_json_ws(&s), scalar::skip_json_ws(&s));
    }
}

/// Checks `TIER-2` pre-rotated 8-heading `[u64; 32]` vehicle footprint bitboards
/// against direct rotated point obstacle checks across map borders and headings.
#[test]
fn autodrive_bitboards_match_direct_rotation() {
    let offsets = [[-1_i16, 0], [0, 0], [1, 0], [2, 0], [0, -1], [0, 1]];
    let boards = build_autodrive_bitboards(&offsets, 16, 16);
    let mut rng = Rng(0xA070_D41E);
    let mut blocked = BitGrid256::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            if rng.below(100) < 10 {
                blocked.set(x, y, true);
            }
        }
    }
    for heading in 0..8 {
        for y in -2_i16..34 {
            for x in -2_i16..34 {
                let direct = offsets.iter().all(|&off| {
                    let [rx, ry] = rotate_heading(off, heading);
                    let mx = i32::from(x) + i32::from(rx);
                    let my = i32::from(y) + i32::from(ry);
                    mx >= 0
                        && my >= 0
                        && mx < i32::from(blocked.width)
                        && my < i32::from(blocked.height)
                        && !blocked.get(mx as u16, my as u16)
                });
                assert_eq!(
                    footprint_clear(&blocked, &boards, [x, y], heading),
                    direct,
                    "heading={heading} pos=({x},{y})"
                );
            }
        }
    }
}

/// Checks runtime dispatch selects scalar when `CRT_KERNEL_BACKEND=scalar`
/// or when `asm-kernels` is disabled, and selects an accelerated backend when
/// enabled on AVX2/BMI2 hardware.
#[test]
fn backend_selection_matches_env_and_feature() {
    let forced_scalar = std::env::var_os("CRT_KERNEL_BACKEND").is_some_and(|v| v == "scalar");
    if !cfg!(feature = "asm-kernels") || forced_scalar {
        assert_eq!(crt_kernel::backend_name(), "scalar");
    } else {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("bmi1")
            && std::arch::is_x86_feature_detected!("bmi2")
            && std::arch::is_x86_feature_detected!("popcnt")
            && std::arch::is_x86_feature_detected!("lzcnt")
        {
            assert_eq!(crt_kernel::backend_name(), "x86_64-avx2-bmi2");
        }
    }
}

/// Checks `BitGrid256` bounds assertions guard against safe mutation beyond 256.
#[test]
#[should_panic]
fn bitgrid_rejects_oversized_width_in_los_ray() {
    let mut grid = BitGrid256::new(16, 16);
    grid.width = 257;
    assert!(!grid.get(256, 0));
    let _ = los_ray(&grid, [0, 0], [256, 0]);
}

/// Checks every `(r, c)` angular bin lies inside its own shadow wedge and that
/// a wall at `(39, 1)` occludes `(40, 1)`, `(41, 1)`, and `(42, 1)` behind it.
#[test]
fn shadowcast_cone_lut_contains_every_blocker_and_occludes_39_1() {
    for r in 1..=crt_kernel::SHADOWCAST_RADIUS {
        let base = r * (r + 1) / 2;
        for c in 0..=r {
            let idx = base + c;
            assert_ne!(
                crt_kernel::CONE_LUT.cones[idx] & (1_u64 << crt_kernel::CONE_LUT.bins[idx]),
                0,
                "blocker ({r},{c}) missed its own angular bin {}",
                crt_kernel::CONE_LUT.bins[idx]
            );
        }
    }
    let mut opaque = BitGrid256::new(120, 120);
    opaque.set(60 + 39, 60 + 1, true);
    let mut vis = BitGrid256::new(120, 120);
    fov_shadowcast60(&opaque, [60, 60], 60, &mut vis);
    assert!(vis.get(60 + 39, 60 + 1));
    for r in [40_u16, 41, 42] {
        assert!(!vis.get(60 + r, 60 + 1), "bleed through wall at r={r}");
    }
}

/// Checks `rotate_heading` matches CRT's square-ring bijection `vehicles::turned`
/// across `[-4..=4]^2` and all 8 headings.
#[test]
fn rotate_heading_is_bijection_matching_vehicles_turned() {
    use std::collections::BTreeSet;
    for heading in 0..8 {
        let mut seen = BTreeSet::new();
        for y in -4_i16..=4 {
            for x in -4_i16..=4 {
                let rotated = rotate_heading([x, y], heading);
                assert!(
                    seen.insert(rotated),
                    "collision at heading={heading} ({x},{y}) -> {rotated:?}"
                );
            }
        }
        assert_eq!(seen.len(), 81);
    }
    assert_eq!(rotate_heading([2, 0], 1), [2, 2]);
    assert_eq!(rotate_heading([3, 0], 1), [3, 3]);
    assert_eq!(rotate_heading([-4, -4], 1), [0, -4]);
    assert_eq!(rotate_heading([2, 0], 2), [0, 2]);
}
