//! Character::modify_morale keeps a separate morale_food_bad entry for
//! each item. The agricultural powder is independent of ordinary morale,
//! including its six-hour plateau and the following six hours of decay.
use super::Training;
use serde::{Deserialize, Serialize};

const PLATEAU: u16 = 360;
const DURATION: u16 = 2 * PLATEAU;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FungicideMorale {
    penalty: u16,
    age_minutes: u16,
}

/// BN truncates the scaled entry after applying logarithmic_range.
pub(super) fn decay(value: u16, after: u16, span: u16) -> u16 {
    (f64::from(value) * super::ledger::fade(after.into(), span.into())) as u16
}

impl FungicideMorale {
    pub(crate) fn valid(self) -> bool {
        (1..=90).contains(&self.penalty) && self.age_minutes < DURATION
    }

    fn net(self) -> u16 {
        if self.age_minutes <= PLATEAU {
            return self.penalty;
        }
        decay(self.penalty, self.age_minutes - PLATEAU, PLATEAU)
    }

    fn advance(self, minutes: u64) -> Option<Self> {
        if minutes >= u64::from(DURATION.saturating_sub(self.age_minutes)) {
            return None;
        }
        Some(Self {
            age_minutes: self.age_minutes + minutes as u16,
            ..self
        })
    }

    fn combine(a: u16, b: u16) -> u16 {
        (f64::from(a).powi(2) + f64::from(b).powi(2)).sqrt() as u16
    }
}

impl Training {
    pub(crate) fn taste_fungicide(&mut self, penalty: u16, cap: u16) {
        if self.has_ledger() {
            return self.record_fungicide(penalty, cap);
        }
        let prior = self.fungicide_morale.map_or(0, FungicideMorale::net);
        self.fungicide_morale = Some(FungicideMorale {
            penalty: FungicideMorale::combine(prior, penalty).min(cap),
            age_minutes: 0,
        });
    }

    pub(crate) fn advance_taste(&mut self, minutes: u64) {
        self.fungicide_morale = self.fungicide_morale.and_then(|t| t.advance(minutes));
        self.pet_play_morale = self.pet_play_morale.and_then(|p| p.advance(minutes));
    }

    pub(crate) fn valid_taste(
        &self,
        initial: &Self,
        minutes: u64,
        enabled: bool,
        moved: bool,
    ) -> bool {
        if let Some(valid) = self.ledger_follows(initial, minutes, moved) {
            return valid;
        }
        let expected = initial.fungicide_morale.and_then(|t| t.advance(minutes));
        self.fungicide_morale == expected
            || (enabled
                && moved
                && self
                    .fungicide_morale
                    .is_some_and(|t| t.valid() && u64::from(t.age_minutes) <= minutes))
    }

    pub(super) fn morale_with_taste(&self) -> i16 {
        // BN truncates the personality multiplier on each morale
        // entry before combining positive and negative groups.
        let mut good_factor = 1.0;
        let mut bad_factor = 1.0;
        if self.temper_morale && self.has_trait("OPTIMISTIC") {
            good_factor *= 1.2;
            bad_factor *= 0.8;
        }
        if self.temper_morale && self.has_trait("BADTEMPER") {
            good_factor *= 0.8;
            bad_factor *= 1.2;
        }
        let bonus = f64::from(self.pet_play_morale());
        let penalty = f64::from(self.fungicide_morale.map_or(0, FungicideMorale::net));
        let good = (f64::from(self.morale.max(0)) * good_factor)
            .trunc()
            .hypot((bonus * good_factor).trunc());
        let bad = (f64::from(self.morale.min(0)) * bad_factor)
            .trunc()
            .hypot((penalty * bad_factor).trunc());
        (good - bad) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN retains all fifteen points through minute 360, truncates
    /// the logistic decay and removes the entry at minute 720.
    #[test]
    fn fungicide_taste_uses_the_measured_decay_and_refresh() {
        let start = FungicideMorale {
            penalty: 15,
            age_minutes: 0,
        };
        for (minutes, remaining) in [
            (0, 15),
            (359, 15),
            (360, 15),
            (361, 14),
            (420, 14),
            (480, 12),
            (540, 7),
            (600, 2),
            (660, 0),
            (719, 0),
        ] {
            let entry = start.advance(minutes).unwrap();
            assert_eq!(entry.net(), remaining);
            assert_eq!(entry.advance(720 - minutes), None);
        }
        assert_eq!(
            FungicideMorale::combine(start.advance(540).unwrap().net(), 15),
            16
        );
    }
}
