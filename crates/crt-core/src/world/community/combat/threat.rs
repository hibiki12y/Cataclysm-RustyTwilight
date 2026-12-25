//! How BN weighs danger (npc::assess_danger, npc::character_danger). Nothing
//! here knows the world, so the numbers can be checked alone.
use crate::{random::Random, Point};

/// NPC_DANGER_VERY_LOW and NPC_DANGER_MAX.
pub(super) const VERY_LOW: f32 = 5.0;
pub(super) const MAX: f32 = 150.0;
/// What a blocked square rates (MAX_FLOAT).
const BLOCKED: f32 = 5e9;

/// The threat map lists the neighbours clockwise from the north-west.
pub(super) const RING: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

/// BN direction_from as an index into the map.
pub(super) fn octant(from: Point, to: Point) -> usize {
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    match (dx.atan2(dy) / (std::f64::consts::PI / 8.0)).trunc() as i32 {
        0 => 5,
        1 | 2 => 4,
        3 | 4 => 3,
        5 | 6 => 2,
        -2 | -1 => 6,
        -4 | -3 => 7,
        -6 | -5 => 0,
        _ => 1,
    }
}

/// The numbers of the resident that judges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Own {
    pub weapon: f64,
    pub percent: i32,
    pub torso: u16,
}

/// The numbers of the person being judged.
#[derive(Clone, Copy)]
pub(super) struct Foe {
    pub weapon: f64,
    pub dodge: f32,
    pub speed: u32,
}

/// character_danger, capped as evaluate_enemy does it. The health and the
/// weapon in the second term are those of the judging resident, also when
/// somebody else is judged: a better weapon gives a smaller number.
pub(super) fn person(mine: &Own, foe: &Foe) -> f32 {
    let mut danger = foe.weapon as f32;
    danger = (f64::from(danger)
        + f64::from(mine.percent) * f64::from(mine.torso) / 100.0 / mine.weapon)
        as f32;
    danger += foe.dodge;
    let danger = (f64::from(danger) * (f64::from(foe.speed) / 100.0).max(0.5)) as f32;
    danger.min(MAX)
}

/// One hostile monster that the resident sees.
pub(super) struct Sighted<T> {
    pub at: Point,
    pub distance: u16,
    pub difficulty: i32,
    pub hp: u16,
    pub max_hp: u16,
    /// Creature::speed_rating: the speed in hundredths, leaping adds a half.
    pub rating: f32,
    /// The line to it is free.
    pub line: bool,
    pub near_friend: bool,
    /// The rules of an ally let it engage this one although it is far.
    pub allowed: bool,
    pub target: T,
}

/// The survivor as a foe of a hostile resident.
pub(super) struct Enemy<T> {
    pub at: Point,
    pub distance: u16,
    pub strength: f32,
    pub speed: u32,
    pub line: bool,
    pub near_friend: bool,
    pub target: T,
}

pub(super) struct Scene<'a, T> {
    pub at: Point,
    pub old: [f32; 8],
    pub fires: &'a [(Point, u16)],
    pub near: u16,
    pub defend: bool,
    /// The rules forbid engaging.
    pub passive: bool,
    /// A follower in trouble goes back to the player.
    pub retreat: bool,
    pub ally: bool,
    pub monsters: &'a [Sighted<T>],
    pub enemy: Option<Enemy<T>>,
    /// The strength of each friend, the survivor last.
    pub helpers: &'a [f32],
}

pub(super) struct Verdict<T> {
    /// After the factor 0.1, before a low one is changed: what flight compares.
    pub raw: f32,
    pub assessment: f32,
    /// The foe to attack and its own danger.
    pub target: Option<(T, f32)>,
    /// `None` when BN returns early and keeps the old map.
    pub map: Option<[f32; 8]>,
}

/// speed_rating of a monster divides the distance.
pub(super) fn scaled(distance: u16, rating: f32) -> f32 {
    (f32::from(distance) / rating).max(1.0)
}

pub(super) fn assess<T: Copy>(scene: &Scene<'_, T>) -> Verdict<T> {
    let mut now = scene.old.map(|v| 0.25 * v);
    for &(at, distance) in scene.fires {
        now[octant(scene.at, at)] += 2.0 * (MAX - f32::from(distance));
    }
    let mut assessment = 0.0f32;
    let mut highest = 1.0f32;
    let mut target = None;
    let held_back = scene.retreat || scene.passive;
    for m in scene.monsters {
        let threat = (m.difficulty as f32).min(MAX);
        assessment += threat;
        if held_back || !m.line {
            continue;
        }
        let scaled = scaled(m.distance, m.rating);
        let wounds = 1.0 - f32::from(m.hp) / f32::from(m.max_hp.max(1));
        let danger = (threat * (wounds * 0.5 + 0.5)).max(VERY_LOW);
        let close = m.distance <= scene.near || (!scene.defend && m.near_friend);
        if !close && scene.ally && !m.allowed {
            continue;
        }
        let priority = (danger - 2.0 * (scaled - 1.0)).max(if close { danger } else { 0.0 });
        now[octant(scene.at, m.at)] += priority;
        if priority > highest {
            highest = priority;
            target = Some((m.target, danger));
        }
    }
    if assessment == 0.0 && scene.enemy.is_none() {
        return Verdict {
            raw: 0.0,
            assessment: 0.0,
            target,
            map: None,
        };
    }
    let help = |assessment: f32, strength: f32| {
        let floor = if assessment >= VERY_LOW {
            VERY_LOW
        } else {
            -10.0
        };
        (assessment - strength * 0.5).max(floor)
    };
    // BN lets the survivor help after the other friends and foes.
    for &strength in scene.helpers {
        assessment = help(assessment, strength);
    }
    if let Some(foe) = &scene.enemy {
        if !held_back && foe.line {
            let scaled = (100 * u32::from(foe.distance) / foe.speed.max(1)).max(1);
            let close = foe.distance <= scene.near || (!scene.defend && foe.near_friend);
            let floor = if close {
                foe.strength.max(VERY_LOW)
            } else {
                0.0
            };
            let priority = (foe.strength - 2.0 * (scaled - 1) as f32).max(floor);
            now[octant(scene.at, foe.at)] += priority;
            if priority > highest {
                target = Some((foe.target, foe.strength));
            }
            assessment += foe.strength;
        }
    }
    assessment *= 0.1;
    let raw = assessment;
    let mut map = [0.0; 8];
    for i in 0..8 {
        map[i] = now[i] + 0.1 * (now[(i + 1) % 8] + now[(i + 7) % 8]);
    }
    if assessment <= 2.0 {
        assessment = -10.0 + 5.0 * assessment;
    }
    Verdict {
        raw,
        assessment,
        target,
        map: Some(map),
    }
}

/// The turns of a flight, when the resident loses heart. Draws `rng(0, 10)`,
/// then `rng(0, 5)` only for a flight.
pub(super) fn runs(mine: f32, bravery: i32, raw: f32, rolls: &mut Random) -> Option<u64> {
    let roll = rolls.below(11) as i32;
    (mine * 0.5 + ((bravery + roll) as f32) < raw).then(|| 5 + rolls.below(6))
}

/// npc::emergency of a resident with full stamina.
pub(super) fn emergency(danger: f32, bravery: i32, percent: i32) -> bool {
    20.0 + danger.max(0.0) > (100 + bravery) as f32
        || f64::from(danger) > f64::from(bravery * 3 * percent) / 100.0
}

/// good_escape_direction. `None` rates a square that cannot be entered. The
/// result is the neighbour to step to, or `None` to stay. It draws once.
pub(super) fn escape(
    rates: [Option<f32>; 8],
    own: Option<Option<f32>>,
    rolls: &mut Random,
) -> Option<usize> {
    let mut best = own.map_or(f32::MAX, |rate| rate.unwrap_or(BLOCKED));
    let mut candidates = vec![None];
    for (i, rate) in rates.into_iter().enumerate() {
        let rate = rate.unwrap_or(BLOCKED);
        if rate == best {
            candidates.push(Some(i));
        } else if rate < best {
            candidates.clear();
            candidates.push(Some(i));
            best = rate;
        }
    }
    candidates[rolls.below(candidates.len() as u64) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// The eight directions of BN's direction_from: check a vector for each
    /// kind of sector, because the threat map is indexed by it.
    #[test]
    fn a_direction_falls_into_the_sector_of_bn() {
        let from = at(10, 10);
        for (to, expected) in [
            (at(13, 10), 3),
            (at(10, 7), 1),
            (at(12, 8), 2),
            (at(15, 11), 3),
            (at(11, 15), 5),
            (at(5, 11), 7),
        ] {
            assert_eq!(octant(from, to), expected, "{to:?}");
        }
    }

    /// character_danger with the numbers of BN: check the strength of a
    /// resident with four weapons, computed by hand from their values. A
    /// better weapon must give a smaller number.
    #[test]
    fn a_better_weapon_makes_the_own_number_smaller() {
        let strength = |weapon: f64| {
            let mine = Own {
                weapon,
                percent: 100,
                torso: 84,
            };
            person(
                &mine,
                &Foe {
                    weapon,
                    dodge: 2.0,
                    speed: 100,
                },
            )
        };
        assert!((strength(3.0469) - 32.616).abs() < 0.01);
        assert!((strength(7.7576) - 20.586).abs() < 0.01);
        assert!((strength(1.1542) - 75.930).abs() < 0.01);
        assert_eq!(strength(0.5178), MAX);
    }

    /// BN runs when half its own number plus bravery plus rng(0, 10) is below
    /// the danger. Check both sides of that limit with every roll.
    #[test]
    fn flight_compares_half_the_strength_with_the_danger() {
        let mut seen = [false; 11];
        for seed in 0..500 {
            let roll = Random(seed).below(11) as usize;
            let turns = runs(32.616, 0, 23.4, &mut Random(seed));
            assert_eq!(turns.is_some(), roll <= 7, "roll {roll}");
            assert!(turns.map_or(true, |t| (5..=10).contains(&t)));
            seen[roll] = true;
        }
        assert_eq!(seen, [true; 11]);
    }

    /// The limits of npc::emergency at full stamina.
    #[test]
    fn an_emergency_needs_more_danger_than_bravery_allows() {
        assert!(!emergency(0.0, 0, 100));
        assert!(emergency(0.5, 0, 100));
        assert!(emergency(0.0, -1, 100));
        assert!(!emergency(20.0, 7, 100));
        assert!(emergency(22.0, 7, 100));
    }

    /// One foe of priority 5 in the north spreads a tenth to both neighbours;
    /// a second look keeps a quarter of the old map first.
    #[test]
    fn the_threat_map_decays_and_spreads() {
        let monsters = [Sighted {
            at: at(10, 7),
            distance: 3,
            difficulty: 5,
            hp: 10,
            max_hp: 10,
            rating: 1.0,
            line: true,
            near_friend: false,
            allowed: true,
            target: 0,
        }];
        let look = |old| {
            let scene = Scene {
                at: at(10, 10),
                old,
                fires: &[],
                near: 6,
                defend: false,
                passive: false,
                retreat: false,
                ally: false,
                monsters: &monsters,
                enemy: None,
                helpers: &[],
            };
            assess(&scene).map.expect("a foe")
        };
        let first = look([0.0; 8]);
        assert_eq!(first, [0.5, 5.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let second = look(first);
        assert!((second[1] - 6.275).abs() < 0.001);
        assert!((second[0] - 0.75).abs() < 0.001);
        assert!((second[7] - 0.0125).abs() < 0.001);
    }

    /// Without any way out every square rates blocked, and the own square of a
    /// flight is not rated: the draw falls on a neighbour.
    #[test]
    fn escape_takes_the_least_threatened_square() {
        let mut rates = [Some(3.0); 8];
        rates[6] = Some(1.0);
        assert_eq!(escape(rates, None, &mut Random(1)), Some(6));
        assert_eq!(escape(rates, Some(Some(0.0)), &mut Random(1)), None);
        assert!(escape([None; 8], None, &mut Random(1)).is_some());
    }
}
