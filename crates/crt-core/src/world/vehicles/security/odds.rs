//! Random draws for hotwiring, car alarms and smashing a security system, from
//! BN `activity_handlers.cpp:1841-1870` and `vehicle_use.cpp:519-551, 1611`.

use crate::random::Random;

/// Result of `hotwire_finish`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Wire {
    /// Clean unlock; alarm state unchanged.
    Clean,
    /// Unlocked; alarm is set to `has_security_working()`.
    Rough,
    /// Alarm was already ringing; unlocked and alarm keeps going.
    Last,
    /// Stays locked; alarm is set to `has_security_working()`.
    Wrong,
}

/// Draw `hotwire_finish`. The second die runs only after the first one fails.
pub(super) fn hotwire(skill: u8, ringing: bool, rolls: &mut Random) -> Wire {
    let s = i32::from(skill);
    if s > 1 + rolls.below(6) as i32 {
        Wire::Clean
    } else if s > rolls.below(5) as i32 {
        Wire::Rough
    } else if ringing {
        Wire::Last
    } else {
        Wire::Wrong
    }
}

/// Outcome of one second of a ringing alarm. `None` means the device stopped
/// working and the alarm shuts off in silence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Call {
    None,
    Sound(u8),
    /// Emits this sound, then turns off (`one_in(1000)`).
    Last(u8),
}

pub(super) fn call(works: bool, rolls: &mut Random) -> Option<Call> {
    if rolls.below(4) != 0 {
        return Some(Call::None);
    }
    if !works {
        return None;
    }
    let volume = 80 + rolls.below(51) as u8;
    if rolls.below(1000) == 0 {
        Some(Call::Last(volume))
    } else {
        Some(Call::Sound(volume))
    }
}

/// Single `r = rng(1, 100)` roll for `smash_security_system`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Smash {
    pub controls: bool,
    pub device: bool,
    pub at_once: bool,
}

pub(super) fn smash(skill: u8, roll: u8) -> Smash {
    let s = u16::from(skill);
    let r = u16::from(roll);
    let hit = (s + 3) * 10;
    Smash {
        controls: 70 / (1 + s) > r,
        device: hit > r,
        at_once: hit / 4 > r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check the `hotwire_finish` probabilities for skills 0, 3 and 5.
    #[test]
    fn hotwire_probabilities() {
        let mut rolls = Random(42);
        let (mut clean, mut rough, mut rest) = (0, 0, 0);
        for _ in 0..30_000 {
            match hotwire(3, false, &mut rolls) {
                Wire::Clean => clean += 1,
                Wire::Rough => rough += 1,
                Wire::Wrong => rest += 1,
                Wire::Last => panic!("alarm is off"),
            }
        }
        assert!((9_670..=10_330).contains(&clean), "{clean}");
        assert!((11_660..=12_340).contains(&rough), "{rough}");
        assert!((7_690..=8_310).contains(&rest), "{rest}");

        assert!((0..2_000).all(|_| !matches!(hotwire(5, false, &mut rolls), Wire::Wrong)));
        assert!((0..2_000).all(|_| !matches!(hotwire(0, false, &mut rolls), Wire::Clean)));
        assert_eq!(hotwire(0, true, &mut rolls), Wire::Last);
    }

    /// Check the alarm sounds once in four seconds in 80..=130 dB and turns off
    /// silently when broken.
    #[test]
    fn alarm_call_rate_and_volume() {
        let mut rolls = Random(9);
        let mut sounds = 0;
        for _ in 0..40_000 {
            match call(true, &mut rolls).unwrap() {
                Call::None => {}
                Call::Sound(v) | Call::Last(v) => {
                    assert!((80..=130).contains(&v));
                    sounds += 1;
                }
            }
        }
        assert!((9_650..=10_350).contains(&sounds), "{sounds}");
        assert!((0..200).any(|_| call(false, &mut rolls).is_none()));
    }

    /// Check `smash_security_system` over all 100 rolls for skills 0, 1, 3, 5, 7.
    #[test]
    fn smash_matches_bn_table() {
        for (skill, controls, device, at_once) in [
            (0, 69, 29, 6),
            (1, 34, 39, 9),
            (3, 16, 59, 14),
            (5, 10, 79, 19),
            (7, 7, 99, 24),
        ] {
            let counts = (1..=100).fold((0, 0, 0), |(c, d, a), r| {
                let s = smash(skill, r);
                (
                    c + u16::from(s.controls),
                    d + u16::from(s.device),
                    a + u16::from(s.at_once),
                )
            });
            assert_eq!(counts, (controls, device, at_once), "skill {skill}");
        }
    }
}
