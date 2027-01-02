//! The hearing of the survivor: what protects the ears, the loud sounds that
//! damage them and what still reaches a mind behind them. BN `sounds.cpp` and
//! `Character::hearing_ability`.

use super::{World, SECOND};
use crate::{random::Random, world::ailments::Dose};

/// A sound that arrives this much louder than the protection gives as many
/// seconds of deafness as it is louder.
const DEAF_FROM: i32 = 130;
/// The longest deafness that one sound adds to an earlier one.
const MOST_SECONDS: u32 = 240;
/// BN `shriek_stun_hearing_protection_threshold`: combined passive and active
/// protection (in dB) that blocks `SHRIEK_STUN`.
const SHRIEK_STUN_PROTECTION: u16 = 40;
const EARS: u64 = 0x6561_7273;

/// What the worn gear takes off a sound, in dB.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HearingProtection {
    pub passive: u8,
    /// Acts on loud sounds only, so it does not dull the hearing.
    pub active: u8,
}

impl HearingProtection {
    /// Combined passive and active dampening, in dB.
    pub(in crate::world) fn total(self) -> u16 {
        u16::from(self.passive) + u16::from(self.active)
    }
}

/// BN: passive protection sharpens the hearing against background noise.
fn plugged(passive: u8) -> f32 {
    match passive {
        0 => 1.,
        191.. => 0.,
        worn => 191. / f32::from(191 - worn),
    }
}

/// The loudness in hundredths of a dB from which a sound may hurt ears of this
/// ability, and from which it always does.
fn thresholds(ability: f32) -> (u64, u64) {
    let bound = |base: f64| {
        let shift = 200. * (f64::from(ability) - 1.);
        (base - shift).floor().max(0.) as u64
    };
    (bound(12_000.), bound(14_000.))
}

/// The seconds of deafness that a sound of this loudness gives, if it hurts.
/// Less than zero shortens a deafness, as BN does from 120 to 129 dB.
fn damage(
    volume: u8,
    protection: HearingProtection,
    ability: f32,
    rng: &mut Random,
) -> Option<i32> {
    let worn = i32::from(protection.passive) + i32::from(protection.active);
    let felt = (i32::from(volume) - worn).max(0);
    let (may, will) = thresholds(ability);
    let roll = may + rng.below(will.saturating_sub(may) + 1);
    (felt > 0 && felt as u64 * 100 >= roll).then(|| felt - DEAF_FROM)
}

/// What the survivor hears, as the sidebar of BN needs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundLevel {
    pub decibels: i32,
    /// The noise of this place without any event.
    pub ambient: i32,
}

/// `dist_vol_loss`: what a sound loses on the way from the square before, in
/// hundredths of a dB.
const LOSS: [u16; 121] = [
    0, 1500, 602, 352, 250, 194, 158, 134, 116, 102, 92, 83, 76, 70, 64, 60, 56, 53, 50, 47, 45,
    42, 40, 39, 37, 35, 34, 33, 32, 30, 29, 28, 28, 27, 26, 25, 24, 24, 23, 23, 22, 21, 21, 20, 20,
    20, 19, 19, 18, 18, 18, 17, 17, 17, 16, 16, 16, 15, 15, 15, 15, 14, 14, 14, 14, 13, 13, 13, 13,
    13, 12, 12, 12, 12, 12, 12, 12, 11, 11, 11, 11, 11, 11, 11, 10, 10, 10, 10, 10, 10, 10, 10, 9,
    9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 7, 7, 7, 7,
];

/// `wind_noise_db`, for a wind in kilometres an hour.
pub(super) fn wind_noise(kmh: u16) -> i32 {
    (2.24 * f64::from(kmh) / 3.6).round().min(150.) as i32
}

impl SoundLevel {
    pub fn relative(self) -> i32 {
        self.decibels - self.ambient
    }

    /// `average_minvol_distance`: the squares until the sound is lost in the
    /// noise of the place.
    pub fn tiles(self) -> u32 {
        let mut left = self.relative() * 100;
        if left <= 0 {
            return 3;
        }
        let mut squares = 0;
        while left > 0 && squares < 250 {
            squares += 1;
            // BN goes to and fro at the end of its table, and the square
            // beyond the table takes nothing.
            let at = if squares < LOSS.len() { squares } else { 120 };
            if squares <= 120 || squares % 2 == 0 {
                left -= i32::from(LOSS[at]);
            }
        }
        squares as u32
    }
}

impl World<'_> {
    /// The protection of everything that is worn.
    pub fn hearing_protection(&self) -> HearingProtection {
        let mut worn = self
            .worn_armor_ids()
            .filter_map(|id| self.instance(id))
            .filter_map(|it| self.item_definition(it.kind)?.hearing)
            .fold(HearingProtection::default(), |sum, (passive, active)| {
                HearingProtection {
                    passive: sum.passive.saturating_add(passive),
                    active: sum.active.saturating_add(active),
                }
            });
        if self.earplugs_active() {
            worn.active = u8::MAX;
        }
        worn
    }

    /// BN `has_shriek_stun_hearing_protection`: deaf-effect immunity, or at
    /// least 40 dB of combined passive and active hearing protection (including
    /// active `bio_earplugs`). Earlier waves checked only worn `DEAF` /
    /// `PARTIAL_DEAF` flags.
    pub(in crate::world) fn shriek_stun_protected(&self) -> bool {
        if self.in_wave(crate::world::gates::COMBAT_SHRIEK_STUN_PROTECTION) {
            self.wards_off("deaf") || self.hearing_protection().total() >= SHRIEK_STUN_PROTECTION
        } else {
            self.worn_armor_ids()
                .filter_map(|id| self.item_definition(self.instance(id)?.kind))
                .any(|d| d.flags.contains("DEAF") || d.flags.contains("PARTIAL_DEAF"))
        }
    }

    /// Whether the survivor hears nothing at all.
    pub fn is_deaf(&self) -> bool {
        self.deafened()
    }

    /// BN Character::hearing_ability: one is an ordinary pair of ears.
    pub fn hearing_ability(&self) -> f32 {
        let amplified = self.bionic_active("bio_ears") && !self.bionic_active("bio_earplugs");
        let ears = if amplified { 3.5 } else { 1. };
        let worn = if self.keen_senses() {
            plugged(self.hearing_protection().passive)
        } else {
            1.
        };
        let slime = if self.in_wave(crate::world::gates::SM_TRAIT_SYMPTOMS)
            && self.has_mutation("PER_SLIME")
        {
            let seed = self.environment.as_ref().map_or(0, |e| e.seed);
            let second = self.elapsed_moves / SECOND;
            let mut rng = Random(seed ^ 0x5045_5253 ^ second);
            crate::world::suffer::traits::per_slime_hearing_mult(&mut rng)
        } else {
            1.
        };
        (ears * slime * self.mutation_modifiers().hearing_modifier * self.hearing_factor() * worn)
            .max(0.)
    }

    /// What the survivor hears of a sound that arrives this loud.
    pub(in crate::world) fn heard_volume(&self, volume: u8) -> u8 {
        if self.is_deaf() {
            return 0;
        }
        // Plugs drown a sound that does not stand out from the background.
        let passive = i32::from(self.hearing_protection().passive);
        let ambient = if self.elevation() < 0 { 25 } else { 35 };
        let ability = self.hearing_ability();
        let keen = (15. + 5. * ability).min(191.) as i32;
        if passive > 0 && i32::from(volume) <= passive + ambient - keen {
            return 0;
        }
        (f32::from(volume) * ability).min(255.) as u8
    }

    /// Let `sounds` equal sounds damage the ears. Each has its own draw.
    pub(in crate::world) fn ring_ears(&mut self, volume: u8, at: u64, sounds: u16, earlier: usize) {
        let Some(seed) = self.environment.as_ref().map(|e| e.seed) else {
            return;
        };
        if !self.keen_senses() || !self.ailments_enabled() {
            return;
        }
        // BN reads the ears once for all sounds of one moment.
        let (protection, ability) = (self.hearing_protection(), self.hearing_ability());
        let second = at.min(self.elapsed_moves) / SECOND;
        let tag = Random(Random(seed ^ EARS).next() ^ at).next();
        for sound in 0..sounds {
            if self.hp == 0 {
                return;
            }
            let mut rng = Random(Random(tag ^ (earlier as u64) << 16 ^ u64::from(sound)).next());
            let Some(seconds) = damage(volume.min(191), protection, ability, &mut rng) else {
                continue;
            };
            if self.wards_off("deaf") {
                return;
            }
            let ache = self.is_deaf();
            if seconds <= 0 {
                if let Ok(less) = u32::try_from(-seconds) {
                    if less > 0 {
                        self.shorten_effect("deaf", less, second);
                    }
                }
                if !ache {
                    continue;
                }
            } else {
                let seconds = u32::try_from(seconds).unwrap_or(0);
                let dose = Dose {
                    id: "deaf",
                    seconds: if ache {
                        seconds.min(MOST_SECONDS)
                    } else {
                        seconds
                    },
                    ..Dose::default()
                };
                if self.dose_at(dose, second).is_err() {
                    return;
                }
            }
            let pain = self.injuries.as_ref().map(|h| h.pain());
            if ache && !self.has_mutation("NOPAIN") && pain.is_some_and(|p| p < 10) {
                let more = rng.below(3) as i64;
                self.spell_pain(-more);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{damage, plugged, thresholds, HearingProtection, Random};

    /// Passive protection raises the hearing by BN's 191 / (191 - dB), so ear
    /// plugs of 40 dB give the 1.2649 that BN reports.
    #[test]
    fn passive_protection_sharpens_hearing() {
        assert_eq!(plugged(0), 1.);
        assert!((plugged(40) - 1.264_9).abs() < 1e-4);
        assert_eq!(plugged(191), 0.);
    }

    /// Better ears are hurt by quieter sounds. The bounds are BN's 120 and 140
    /// dB, less 2 dB for each point of ability above one.
    #[test]
    fn thresholds_fall_with_ability() {
        assert_eq!(thresholds(1.), (12_000, 14_000));
        assert_eq!(thresholds(plugged(40)), (11_947, 13_947));
        assert_eq!(thresholds(100.), (0, 0));
    }

    /// A sound of 140 dB always hurts bare ears and one of 119 never does. Its
    /// seconds are the dB over 130, so a quieter one that hurts gives less than
    /// zero. Both kinds of protection come off first.
    #[test]
    fn damage_follows_the_felt_loudness() {
        let none = HearingProtection::default();
        let muffs = HearingProtection {
            passive: 0,
            active: 40,
        };
        for seed in 0..50 {
            let mut rng = Random(seed);
            assert_eq!(damage(159, none, 1., &mut rng), Some(29));
            assert_eq!(damage(119, none, 1., &mut rng), None);
            assert_eq!(damage(159, muffs, 1., &mut rng), None);
        }
        let low: Vec<_> = (0..200)
            .filter_map(|seed| damage(127, none, 1., &mut Random(seed)))
            .collect();
        assert!(!low.is_empty() && low.iter().all(|&s| s == -3));
    }

    /// What: the number of squares in the sidebar. Why: BN shows 4 for a
    /// step of 60 dB in a quiet room and 3 for silence, not the dB. How:
    /// compare levels with the values that BN showed or its table gives.
    #[test]
    fn a_level_becomes_the_squares_of_bn() {
        let tiles = |decibels, ambient| super::SoundLevel { decibels, ambient }.tiles();
        assert_eq!(tiles(35, 35), 3);
        assert_eq!(tiles(25, 35), 3);
        assert_eq!(tiles(60, 35), 4);
        assert_eq!(tiles(36, 35), 1);
        assert_eq!(tiles(180, 35), 250);
        assert_eq!(super::wind_noise(0), 0);
        assert_eq!(super::wind_noise(16), 10);
    }

    /// Combined passive and active protection sums in `u16` so worn gear plus
    /// `bio_earplugs` (`u8::MAX`) never overflows when checking the 40 dB
    /// `SHRIEK_STUN` threshold.
    #[test]
    fn hearing_protection_total_sums_without_overflow() {
        assert_eq!(HearingProtection::default().total(), 0);
        assert_eq!(
            HearingProtection {
                passive: 20,
                active: 19,
            }
            .total(),
            39
        );
        assert_eq!(
            HearingProtection {
                passive: 20,
                active: 20,
            }
            .total(),
            40
        );
        assert_eq!(
            HearingProtection {
                passive: 80,
                active: u8::MAX,
            }
            .total(),
            335
        );
    }
}
