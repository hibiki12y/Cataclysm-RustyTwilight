//! Wild-miss deflection and throwing-skill formulas from BN:
//! - `src/ballistics.cpp:395-456` (`projectile_attack` wild misses capped at 30°)
//! - `src/ranged.cpp:1768-1840` (`throw_dispersion`, `throw_damage_projectile`, `throw_stamina_cost`)

use crate::random::Random;
use crate::Point;

/// BN `ballistics.cpp:402`: wild misses are capped at ±30 degrees.
const MAX_WILD_MISS_RAD: f64 = std::f64::consts::FRAC_PI_6;

/// BN `roll_remainder`: rounds away from zero with probability `|fract|`.
fn roll_remainder(v: f64, u: f64) -> i32 {
    let extra = if u < v.fract().abs() {
        v.signum() as i32
    } else {
        0
    };
    v.trunc() as i32 + extra
}

/// Computes the deflected endpoint for a wild miss (`missed_by_tiles >= 1.0`).
/// Follows BN `src/ballistics.cpp:395-425`: caps angle at ±30°, picks a new
/// range randomly, and steps by `(sgn(dx), sgn(dy))` if rounding collapses to
/// `source`.
pub(super) fn wild_miss_target(
    source: Point,
    target: Point,
    dispersion_arcmin: f64,
    missed_by_tiles: f64,
    max_range: u16,
    no_overshoot: bool,
    rolls: &mut Random,
) -> Point {
    let dx = f64::from(target.x) - f64::from(source.x);
    let dy = f64::from(target.y) - f64::from(source.y);
    let base_rad = dy.atan2(dx);
    let cap_rad = (dispersion_arcmin / 60.0)
        .to_radians()
        .abs()
        .min(MAX_WILD_MISS_RAD);
    let sign = if rolls.below(2) == 0 { 1.0 } else { -1.0 };
    let rad = base_rad + sign * cap_rad;

    let range = source.x.abs_diff(target.x).max(source.y.abs_diff(target.y)) as i32;
    let offset = range.min(missed_by_tiles.sqrt() as i32);
    let (lo, hi) = if no_overshoot {
        (range - offset, range + offset)
    } else {
        (range - offset, i32::from(max_range))
    };
    let (lo, hi) = if hi < lo { (hi, lo) } else { (lo, hi) };
    let span = (hi - lo + 1).max(1) as u64;
    let new_range = (lo + rolls.below(span) as i32).max(1) as f64;

    let rx = roll_remainder(new_range * rad.cos(), rolls.uniform());
    let ry = roll_remainder(new_range * rad.sin(), rolls.uniform());
    let mut nx = i32::from(source.x) + rx;
    let mut ny = i32::from(source.y) + ry;
    if nx == i32::from(source.x) && ny == i32::from(source.y) {
        nx += dx.signum() as i32;
        ny += dy.signum() as i32;
    }
    Point {
        x: nx.clamp(0, i32::from(u16::MAX)) as u16,
        y: ny.clamp(0, i32::from(u16::MAX)) as u16,
    }
}

/// BN `src/ranged.cpp:1779-1799`: throwing dispersion with throwing skill
/// (`10 * difficulty / (6 * skill + 20)`: 50% at skill 0 down to 12.5% at
/// skill 10) and 4× blind penalty.
pub(super) fn throw_dispersion(
    throw_skill: u8,
    difficulty: u64,
    dodge_penalty: u64,
    eye_penalty: u64,
    blind: bool,
) -> u64 {
    let skill = u64::from(throw_skill.min(10));
    let mut dispersion = 10 * difficulty / (6 * skill + 20) + dodge_penalty + eye_penalty;
    if blind {
        dispersion = dispersion.saturating_mul(4);
    }
    dispersion
}

/// BN `src/ranged.cpp:1807`: `proj.speed = log2(max(1, skill) * max(1, str))`.
pub(super) fn throw_speed(throw_skill: u8, strength: u8) -> u16 {
    let product = f64::from(throw_skill.max(1)) * f64::from(strength.max(1));
    product.log2().max(0.0) as u16
}

/// BN `src/ranged.cpp:1809`: kinetic bash bonus from throw speed and mass.
pub(super) fn throw_bash_bonus(weight_mg: u64, throw_skill: u8, strength: u8) -> u16 {
    let speed = f64::from(throw_skill.max(1)) * f64::from(strength.max(1));
    let speed = speed.log2().max(0.0);
    let mass_kg = weight_mg as f64 / 1_000_000.0;
    (0.5 * mass_kg * speed * speed).max(0.0) as u16
}

/// BN `src/ranged.cpp:1826-1834`: stamina cost reduced by throwing skill.
pub(super) fn throw_stamina_cost(weight_mg: u64, arm_encumb: u32, throw_skill: u8) -> u32 {
    let base = weight_mg / 16_000 + u64::from(arm_encumb) * 2 + 50;
    let cost = base.saturating_sub(u64::from(throw_skill));
    u32::try_from(cost).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wild_miss_caps_angle_at_thirty_degrees() {
        let mut rolls = Random(0x1234_5678);
        let source = Point { x: 10, y: 10 };
        let target = Point { x: 20, y: 10 };
        for _ in 0..32 {
            let p = wild_miss_target(source, target, 10_000.0, 9.0, 20, false, &mut rolls);
            let angle = (f64::from(p.y) - f64::from(source.y))
                .atan2(f64::from(p.x) - f64::from(source.x))
                .abs();
            // Allow modest grid rounding slack around 30 degrees.
            assert!(
                angle <= MAX_WILD_MISS_RAD + 0.15,
                "angle too large: {angle}"
            );
        }
        // Non-clamped input: 600 arcminutes = 10 degrees (must stay near 10°, not 30°).
        let ten_deg = 10.0_f64.to_radians();
        for _ in 0..32 {
            let p = wild_miss_target(source, target, 600.0, 9.0, 20, false, &mut rolls);
            let angle = (f64::from(p.y) - f64::from(source.y))
                .atan2(f64::from(p.x) - f64::from(source.x))
                .abs();
            assert!(
                angle <= ten_deg + 0.15 && angle < MAX_WILD_MISS_RAD - 0.1,
                "expected ~10 deg, got {angle}"
            );
        }
    }

    #[test]
    fn throwing_skill_improves_dispersion_speed_damage_and_stamina() {
        let d0 = throw_dispersion(0, 1000, 0, 0, false);
        let d10 = throw_dispersion(10, 1000, 0, 0, false);
        assert_eq!(d0, 500);
        assert_eq!(d10, 125);
        assert_eq!(throw_dispersion(10, 1000, 0, 0, true), 500);

        assert!(throw_speed(8, 8) > throw_speed(0, 8));
        assert!(throw_bash_bonus(500_000, 8, 8) > throw_bash_bonus(500_000, 0, 8));
        assert_eq!(
            throw_stamina_cost(160_000, 5, 10) + 10,
            throw_stamina_cost(160_000, 5, 0)
        );
    }
}
