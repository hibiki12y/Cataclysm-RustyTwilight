//! The numbers of BN for the body of a resident. Nothing here reads the world.

use crate::{BodyPart, MutationModifiers};

/// BN's `sort_order` of the main parts: ties and rolls go head first.
pub(super) const CARE_ORDER: [BodyPart; 6] = [
    BodyPart::Head,
    BodyPart::Torso,
    BodyPart::ArmL,
    BodyPart::ArmR,
    BodyPart::LegL,
    BodyPart::LegR,
];

/// `rest_quality` of a sleeper on the ground.
pub(super) const REST: f32 = 0.85;
/// BN `islot_comestible::kcal_per_nutr`.
const KCAL_PER_NUTR: f32 = 2500.0 / 288.0;
/// The painkiller effects of BN: seconds per tick, painkiller per tick and
/// the value that the effect does not push beyond (0: none).
const PAINKILLERS: [(&str, u64, u16, u16); 4] = [
    ("pkill1", 42, 1, 15),
    ("pkill2", 42, 2, 0),
    ("pkill3", 12, 1, 0),
    ("pkill_l", 120, 1, 40),
];

/// The HP that `Character::regen` gives every part in five minutes.
/// Negative is rot.
pub(super) fn natural(rate: f32, slept: bool, body: MutationModifiers, health: i32) -> f32 {
    healing_rate(rate, if slept { REST } else { 0.0 }, body, health) * 300.0
}

/// `Character::healing_rate` in HP per second, for `rest` from 0 to 1.
pub(in crate::world) fn healing_rate(
    rate: f32,
    rest: f32,
    body: MutationModifiers,
    health: i32,
) -> f32 {
    let awake = rate * body.healing_awake;
    let mut total = if awake > 0.0 {
        awake
    } else if rest < 1.0 {
        (1.0 - rest) * awake
    } else {
        0.0
    };
    let asleep = rest * rate * (1.0 + body.healing_resting);
    if asleep > 0.0 {
        total += asleep * (1.0 + health as f32 / 200.0);
    }
    if total.abs() < 0.000007 {
        return 0.0;
    }
    total * (1.0 + body.hp_modifier.min(0.0))
}

/// What `healing_rate_medicine` multiplies the dressing rate with.
pub(super) fn medicine_factor(slept: bool, body: MutationModifiers, health: i32) -> f32 {
    let rest = if slept { REST } else { 0.0 };
    let health = health as f32;
    (1.0 + body.healing_resting)
        * (1.0 + rest)
        * (1.0 + health / if health > 0.0 { 200.0 } else { 400.0 })
        * (1.0 + body.hp_modifier.min(0.0))
}

/// `patient_assessment`: a part with this much health or less wants care.
pub(super) fn threshold(part: BodyPart, max: u16) -> u16 {
    let percent: u32 = if part.is_vital() { 80 } else { 75 };
    (percent * u32::from(max) / 100) as u16
}

/// What the eater of `rate_food` looks at.
#[derive(Clone, Copy, Debug)]
pub(super) struct Morsel {
    pub kcal: i32,
    pub quench: i32,
    pub fun: i32,
    pub healthy: i32,
    pub parasites: bool,
    pub used: bool,
    /// Age divided by shelf life.
    pub rot: f32,
}

pub(super) fn nutrition(kcal: i32) -> i32 {
    (kcal as f32 / KCAL_PER_NUTR) as i32
}

/// BN `rate_food`. Zero or less: not wanted.
pub(super) fn rate_food(food: &Morsel, want_hunger: i32, want_quench: i32) -> f32 {
    let nutr = nutrition(food.kcal);
    let (quench, rot) = (food.quench, food.rot);
    if food.parasites || (nutr <= 0 && quench <= 0) || food.used || rot >= 1.0 {
        return 0.0;
    }
    let mut weight = (10.0 * rot).max(1.0);
    if food.fun < 0 {
        weight /= (1 - food.fun) as f32;
    }
    if food.healthy < 0 {
        weight /= (1 - food.healthy) as f32;
    }
    if rot < 0.9 && quench > want_quench {
        weight -= (1.0 - rot) * (quench - want_quench) as f32;
    }
    if quench < 0 && want_quench > 0 && want_hunger < want_quench {
        weight = weight * want_hunger as f32 / want_quench as f32;
    }
    if nutr > want_hunger {
        if nutr >= 5 {
            return 0.0;
        }
        if rot < 0.9 {
            weight /= (nutr - want_hunger) as f32;
        }
    }
    weight
}

/// The part of `npc::value` for food that the resident would eat. `missing`
/// is the energy that the reserve lacks.
pub(super) fn food_worth(kcal: i32, quench: i32, missing: i32, thirst: i32) -> i32 {
    let nutr = nutrition(kcal);
    let mut value = i32::from(nutr > 0 || quench > 0);
    if missing > 500 {
        value += (nutr + (missing - 500) / 10) / 6;
    }
    if thirst > 120 {
        value += (quench + thirst - 120) / 4;
    }
    value.max(0)
}

/// `npc::value` after the food part: fifty for each point, a premium for a
/// new tool and the price.
pub(super) fn worth(points: i32, price: i32, new_tool: bool) -> i32 {
    let premium = if new_tool {
        (f64::from(price) * 0.2) as i32
    } else {
        0
    };
    points
        .saturating_mul(50)
        .saturating_add(premium)
        .saturating_add(price)
}

/// BN `wildcard_match` of a pickup rule, without case.
pub(super) fn matches_rule(rule: &str, name: &str) -> bool {
    let (rule, name) = (rule.to_lowercase(), name.to_lowercase());
    if !rule.contains('*') {
        return rule == name;
    }
    let mut parts = rule.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut tail = parts.peekable();
    while let Some(part) = tail.next() {
        if tail.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

pub(super) fn is_painkiller_effect(id: &str) -> bool {
    PAINKILLERS.iter().any(|row| row.0 == id)
}

/// The painkiller after one dose of `effect` acted in the seconds
/// `(from, to]`.
pub(super) fn relieve(effect: &str, painkiller: u16, from: u64, to: u64) -> u16 {
    let Some(&(_, period, amount, cap)) = PAINKILLERS.iter().find(|row| row.0 == effect) else {
        return painkiller;
    };
    let ticks = (to / period).saturating_sub(from / period);
    let gain = u16::try_from(ticks.saturating_mul(u64::from(amount))).unwrap_or(u16::MAX);
    let next = painkiller.saturating_add(gain);
    if cap == 0 {
        next
    } else {
        next.min(cap.max(painkiller))
    }
}

/// `inventory::has_enough_painkiller`.
pub(super) fn enough_painkiller(item: &str, pain: u16) -> bool {
    matches!(item, "tramadol" | "codeine")
        || item == "aspirin" && pain <= 35
        || item == "oxycodone" && pain >= 50
}

/// `inventory::most_appropriate_painkiller`: the lowest is taken.
pub(super) fn painkiller_distance(item: &str, pain: u16) -> Option<i32> {
    let off = |aim: i32| (i32::from(pain) - aim).abs();
    match item {
        "aspirin" => Some(off(15)),
        "codeine" => Some(off(30)),
        "oxycodone" => Some(off(60)),
        "heroin" => Some(off(100)),
        "tramadol" => Some(off(40) / 2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the recovery of one five-minute tick. Why: the numbers must be
    /// BN's. How: call the formula with and without sleep and traits.
    #[test]
    fn natural_recovery_needs_sleep() {
        let plain = MutationModifiers::default();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-6, "{a} {b}");
        near(natural(0.0002, true, plain, 0), 0.051);
        near(natural(0.0002, true, plain, 100), 0.0765);
        near(natural(0.0002, true, plain, -200), 0.0);
        near(natural(0.0002, false, plain, 0), 0.0);
        let mut fast = plain;
        fast.healing_awake = 0.2;
        near(natural(0.0002, false, fast, 0), 0.012);
        fast.healing_awake = -0.1;
        near(natural(0.0002, false, fast, 0), -0.006);
        let mut resting = plain;
        resting.healing_resting = 0.5;
        near(natural(0.0002, true, resting, 0), 0.0765);
    }

    /// What: thresholds of care and the food rating. Why: they decide what a
    /// resident does. How: compare with numbers worked out from BN.
    #[test]
    fn thresholds_and_food_ratings() {
        assert_eq!(threshold(BodyPart::Torso, 84), 67);
        assert_eq!(threshold(BodyPart::ArmL, 84), 63);
        let ration = Morsel {
            kcal: 300,
            quench: 0,
            fun: 0,
            healthy: 0,
            parasites: false,
            used: false,
            rot: 0.0,
        };
        assert_eq!(rate_food(&ration, 150, 0), 1.0);
        assert_eq!(rate_food(&ration, 33, 0), 0.0);
        let dull = Morsel { fun: -4, ..ration };
        assert_eq!(rate_food(&dull, 150, 0), 0.2);
        let old = Morsel { rot: 0.5, ..ration };
        assert_eq!(rate_food(&old, 150, 0), 5.0);
        let rotten = Morsel { rot: 1.0, ..ration };
        assert_eq!(rate_food(&rotten, 150, 0), 0.0);
        let soup = Morsel {
            quench: 50,
            ..ration
        };
        assert_eq!(rate_food(&soup, 150, 30), -19.0);
        let used = Morsel {
            used: true,
            ..ration
        };
        assert_eq!(rate_food(&used, 150, 0), 0.0);
        let dry = Morsel {
            quench: -5,
            ..ration
        };
        assert_eq!(rate_food(&dry, 40, 80), 0.5);
    }

    /// What: painkiller effects and rules of pickup names. Why: both are
    /// tables of BN. How: run a dose over an interval and match names.
    #[test]
    fn painkillers_and_pickup_names() {
        assert_eq!(relieve("pkill2", 0, 0, 300), 14);
        assert_eq!(relieve("pkill1", 14, 0, 300), 15);
        assert_eq!(relieve("pkill_l", 0, 0, 300), 2);
        assert!(enough_painkiller("aspirin", 35) && !enough_painkiller("aspirin", 36));
        assert_eq!(painkiller_distance("tramadol", 20), Some(10));
        assert!(matches_rule("*jerky", "Meat jerky"));
        assert!(matches_rule("meat*ky", "meat jerky"));
        assert!(!matches_rule("jerky", "meat jerky"));
    }
}
