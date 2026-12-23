//! A pet has one morale entry shared by repeated play sessions. BN
//! combines positive entries by the square root of their squared bonuses.
use super::Training;
use serde::{Deserialize, Serialize};

const PLATEAU: u16 = 25;
const DURATION: u16 = 5 * 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PetPlayMorale {
    bonus: u16,
    age_minutes: u16,
}

impl PetPlayMorale {
    pub(crate) fn valid(self) -> bool {
        (3..=10).contains(&self.bonus) && self.age_minutes < DURATION
    }

    fn net(self) -> u16 {
        if self.age_minutes <= PLATEAU {
            self.bonus
        } else {
            super::taste::decay(self.bonus, self.age_minutes - PLATEAU, DURATION - PLATEAU)
        }
    }

    pub(super) fn advance(self, minutes: u64) -> Option<Self> {
        if minutes >= u64::from(DURATION.saturating_sub(self.age_minutes)) {
            return None;
        }
        Some(Self {
            age_minutes: self.age_minutes + minutes as u16,
            ..self
        })
    }
}

impl Training {
    pub fn pet_play_morale(&self) -> u16 {
        self.ledger_pet_play()
            .unwrap_or_else(|| self.pet_play_morale.map_or(0, PetPlayMorale::net))
    }

    pub(crate) fn finish_pet_play(&mut self, bonus: u16) {
        if self.has_ledger() {
            return self.record_pet_play(bonus);
        }
        let points = f64::from(self.pet_play_morale()).hypot(f64::from(bonus)) as u16;
        self.pet_play_morale = Some(PetPlayMorale {
            bonus: points.min(10),
            age_minutes: 0,
        });
    }

    pub(crate) fn valid_pet_play(
        &self,
        initial: &Self,
        minutes: u64,
        enabled: bool,
        elapsed: u64,
    ) -> bool {
        if let Some(valid) = self.mood_effects_follow(initial, elapsed) {
            return valid;
        }
        self.pet_play_morale == initial.pet_play_morale.and_then(|p| p.advance(minutes))
            || enabled
                && elapsed > 0
                && self
                    .pet_play_morale
                    .is_some_and(|p| p.valid() && u64::from(p.age_minutes) <= minutes)
    }
}
