//! Connect paid actions and the world clock to character progression.
use super::{Outcome, World, MOVES_PER_TURN};
use crate::character::{CharacterProfile, Training};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub fn enable_training(&mut self, profile: &CharacterProfile) -> Result<()> {
        let player = self.survivor.context("training requires a survivor")?;
        let base = profile.survivor(self.map.catalog());
        ensure!(
            self.elapsed_moves == 0
                && self.training.is_none()
                && self.hp > 0
                && player
                    == crate::Survivor {
                        stamina: player.stamina,
                        ..base
                    },
            "invalid starting skills"
        );
        self.training = Some(Training::new(profile, self.combat.0));
        Ok(())
    }

    pub fn training(&self) -> Option<&Training> {
        self.training.as_ref()
    }

    pub fn practice(&mut self, skill: &str, amount: u32, cap: u8) -> u32 {
        #[cfg(feature = "lua")]
        if self.lua_session.as_ref().is_some_and(|s| s.no_practice) {
            return 0;
        }
        let Some(training) = &mut self.training else {
            return 0;
        };
        let earned = training.gain(skill, amount, cap);
        if skill == "melee" {
            self.survivor.as_mut().expect("training survivor").melee = training.level("melee");
        }
        earned
    }

    pub fn adjust_morale(&mut self, points: i16) {
        if let Some(training) = &mut self.training {
            training.adjust_morale(points);
        }
    }

    pub fn skill(&self, id: &str) -> u8 {
        self.training().map_or(0, |t| t.level(id))
    }

    pub fn perception(&self) -> u8 {
        let base = self.training().map_or(8, |t| t.stats.perception);
        let base = self.mutation_modifiers().perception.apply(base);
        #[cfg(feature = "lua")]
        let base = self.rpg_attribute(base, 3);
        (i32::from(base)
            + self.implant_stat("PER")
            + self.native_bonus(|e| e.perception)
            + self.spell_bonus(|r| r.perception))
        .clamp(1, 20) as u8
    }

    pub(super) fn advance_training(&mut self, start: u64, result: Outcome) {
        if self.training.is_none() || self.hp == 0 {
            return;
        }
        const MINUTE: u64 = 60 * MOVES_PER_TURN as u64;
        for _ in start / MINUTE..self.elapsed_moves / MINUTE {
            let fatigue = self.needs.as_ref().map_or(0, |n| n.fatigue);
            let pain = self.perceived_pain();
            self.training
                .as_mut()
                .expect("training enabled")
                .minute(fatigue, pain);
        }
        match result {
            Outcome::Missed | Outcome::Hit | Outcome::Killed => {
                let points = match result {
                    Outcome::Missed => 4,
                    Outcome::Hit => 12,
                    _ => 20,
                };
                self.practice("melee", points, 10);
                if result == Outcome::Killed {
                    self.adjust_morale(3);
                }
            }
            Outcome::Fired | Outcome::Misfire => {
                let gun = self
                    .wielded_ranged()
                    .and_then(|g| self.map.catalog().gun_stats(g.weapon));
                if let Some(gun) = gun {
                    self.practice(
                        &gun.skill,
                        if result == Outcome::Misfire { 5 } else { 10 },
                        10,
                    );
                }
                self.practice("gun", if result == Outcome::Misfire { 5 } else { 6 }, 10);
            }
            Outcome::Thrown => {
                self.practice("throw", 8, 10);
            }
            Outcome::Bandaged => {
                self.practice("firstaid", 20, 8);
                self.adjust_morale(1);
            }
            Outcome::Consumed(item) => {
                if let Some(food) = self.map.catalog().food_stats(item) {
                    let gain = if food.contamination > 0 || food.unsafe_to_eat {
                        -4
                    } else if food.kcal > 0 {
                        2
                    } else {
                        1
                    };
                    self.adjust_morale(gain);
                }
            }
            _ => {}
        }
    }
}
