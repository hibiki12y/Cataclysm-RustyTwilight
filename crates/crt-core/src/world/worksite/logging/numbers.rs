//! The numbers of BN's wood work (`iuse.cpp`, `activity_handlers.cpp`,
//! `math/line.cpp`). Nothing here knows the world.

use crate::random::Random;

/// BN `iuse::chop_moves`: moves of work for a tree, a trunk or a stump.
/// Whole seconds, at least ten minutes. `axe` is the AXE level of the tool.
pub(super) fn chop_moves(attribute: i32, axe: i16) -> u32 {
    let seconds = (60 - attribute) * 60 / i32::from(axe.max(1));
    seconds.max(600).unsigned_abs() * 100
}

/// BN `line_to` with a slope. The start is left out, unless it is the end too.
pub(super) fn fall_line(from: [i32; 2], to: [i32; 2], slope: i32) -> Vec<[i32; 2]> {
    let d = [to[0] - from[0], to[1] - from[1]];
    if d == [0, 0] {
        return vec![from];
    }
    let s = d.map(i32::signum);
    let a = d.map(|v| v.abs() * 2);
    let (mut at, mut t, mut line) = (from, slope, Vec::new());
    if a[0] == a[1] {
        while at[0] != to[0] {
            at = [at[0] + s[0], at[1] + s[1]];
            line.push(at);
        }
        return line;
    }
    let long = usize::from(a[0] < a[1]);
    let short = 1 - long;
    while at[long] != to[long] {
        if t > 0 {
            at[short] += s[short];
            t -= a[long];
        }
        at[long] += s[long];
        t += a[short];
        line.push(at);
    }
    line
}

/// What felling a tree or splitting wood takes out of the worker.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Effort {
    pub kcal: i32,
    pub thirst: i32,
    pub fatigue: i32,
    pub stamina: u32,
}

/// BN's integer divisions of `chop_moves`, each at least one.
pub(super) fn effort(moves: u32) -> Effort {
    let per = |moves_of_one: u32| (moves / moves_of_one).max(1);
    let signed = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    Effort {
        kcal: signed(per(8_000)),
        thirst: signed(per(72_000)),
        fatigue: signed(per(36_000)),
        stamina: per(1_000),
    }
}

/// The stamina that athletics still lets go, as in BN `mod_stamina`: in
/// `f32` and cut toward zero.
pub(super) fn eased(stamina: u32, athletics: u8) -> u32 {
    let cost = ((30.0_f32 - f32::from(athletics)) / 30.0).max(0.667);
    (stamina as f32 * cost) as u32
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Planks {
    pub planks: u32,
    pub scraps: u32,
}

/// BN `chop_planks_finish`. `cut` is the normal sample around
/// 2 + fabrication, which may be negative.
pub(super) fn planks(cut: f64, rolls: &mut Random) -> Planks {
    let cut = cut as i32;
    let wasted = 10_i32.saturating_sub(cut);
    let scraps = between(wasted, wasted.saturating_mul(3), rolls);
    Planks {
        planks: cut.clamp(0, 10).unsigned_abs(),
        scraps: scraps.max(0).unsigned_abs(),
    }
}

/// BN `rng`, which swaps reversed bounds. It always draws once.
pub(super) fn between(low: i32, high: i32, rolls: &mut Random) -> i32 {
    let (low, high) = (i64::from(low.min(high)), i64::from(low.max(high)));
    let span = (high - low).unsigned_abs() + 1;
    i32::try_from(low + rolls.below(span) as i64).expect("between two numbers of i32")
}
