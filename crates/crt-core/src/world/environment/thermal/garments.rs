//! Bonus warmth from pockets, hoods and collars, and rain blocking for
//! `RAINPROOF` garments, matching BN `set_bonus_clothing_map`,
//! `warmth::bonus_from_clothing`, and `weather_effect::wet_player`.

use super::ThermalClothing;
use crate::{random::Random, ThermalPart};
use std::collections::BTreeSet;

/// BN clears pocket warmth when the wielded item is at least 500 ml.
pub(super) const POCKET_VOLUME_LIMIT_ML: i64 = 500;
/// BN clears hood/collar warmth when head/mouth encumbrance is at least 10.
pub(super) const BONUS_ENCUMBRANCE_LIMIT: u32 = 10;
/// BN `RAINPROOF` gear leaks with probability 1/50 (`!one_in(50)`).
pub(super) const RAINPROOF_LEAK_DENOM: u64 = 50;

/// Maximum warmth of eligible bonus garments per part (`warmth::bonus_from_clothing`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct BonusWarmth {
    head: Option<i16>,
    mouth: Option<i16>,
    hands: Option<i16>,
}

impl BonusWarmth {
    pub(super) fn record(&mut self, flags: &BTreeSet<String>, warmth: i16) {
        let update = |slot: &mut Option<i16>| {
            *slot = Some(slot.map_or(warmth, |prev| prev.max(warmth)));
        };
        if flags.contains("HOOD") {
            update(&mut self.head);
        }
        if flags.contains("COLLAR") {
            update(&mut self.mouth);
        }
        if flags.contains("POCKETS") {
            update(&mut self.hands);
        }
    }

    pub(super) fn apply(
        self,
        layers: &mut [ThermalClothing; 11],
        weapon_volume_ml: i64,
        head_enc: u32,
        mouth_enc: u32,
    ) {
        let add = |layer: &mut ThermalClothing, bonus: i16| {
            layer.warmth = layer
                .warmth
                .saturating_add(i32::from(bonus))
                .clamp(-1000, 1000);
        };
        if head_enc < BONUS_ENCUMBRANCE_LIMIT {
            if let Some(bonus) = self.head {
                add(&mut layers[ThermalPart::Head as usize], bonus);
            }
        }
        if mouth_enc < BONUS_ENCUMBRANCE_LIMIT {
            if let Some(bonus) = self.mouth {
                add(&mut layers[ThermalPart::Mouth as usize], bonus);
            }
        }
        if weapon_volume_ml < POCKET_VOLUME_LIMIT_ML {
            if let Some(bonus) = self.hands {
                add(&mut layers[ThermalPart::HandL as usize], bonus);
                add(&mut layers[ThermalPart::HandR as usize], bonus);
            }
        }
    }
}

/// Whether `RAINPROOF` clothing blocks rain this tick (`!one_in(50)`).
/// Submersion in water never calls this; only `WATERPROOF` stops water immersion.
pub(super) fn rain_blocked(wears_rainproof: bool, rng: &mut Random) -> bool {
    wears_rainproof && rng.below(RAINPROOF_LEAK_DENOM) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// What: `BonusWarmth` keeps the max warmth per flag and gates hands, head,
    /// and mouth on volume (<500 ml) and encumbrance (<10). Why: BN uses
    /// `std::max` in `warmth::bonus_from_clothing` and clears slots at those
    /// thresholds. How: record two garments and apply below and at each limit.
    #[test]
    fn bonus_warmth_takes_max_and_respects_thresholds() {
        let mut bonus = BonusWarmth::default();
        bonus.record(&flags(&["HOOD", "COLLAR", "POCKETS"]), 15);
        bonus.record(&flags(&["HOOD", "POCKETS"]), 30);

        let mut layers = [ThermalClothing::default(); 11];
        bonus.apply(&mut layers, 499, 9, 9);
        assert_eq!(layers[ThermalPart::Head as usize].warmth, 30);
        assert_eq!(layers[ThermalPart::Mouth as usize].warmth, 15);
        assert_eq!(layers[ThermalPart::HandL as usize].warmth, 30);
        assert_eq!(layers[ThermalPart::HandR as usize].warmth, 30);

        let mut blocked = [ThermalClothing::default(); 11];
        bonus.apply(&mut blocked, 500, 10, 10);
        assert!(blocked.iter().all(|l| l.warmth == 0));
    }

    /// What: `rain_blocked` blocks rain 49/50 of the time for `RAINPROOF` gear
    /// and never blocks when not wearing `RAINPROOF`. Why: BN checks
    /// `!one_in(50)`. How: sample 5000 draws from a fixed seed.
    #[test]
    fn rainproof_blocks_with_bn_odds() {
        let mut rng = Random(42);
        assert!(!rain_blocked(false, &mut rng));
        let blocked = (0..5000).filter(|_| rain_blocked(true, &mut rng)).count();
        assert!((4800..=4980).contains(&blocked), "blocked {blocked}/5000");
    }
}
