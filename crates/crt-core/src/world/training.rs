//! Connect paid actions and the world clock to character progression.
use super::{ailments::SavedAilments, Happening, Outcome, World, MOVES_PER_TURN};
use crate::character::{
    CharacterProfile, Ledger, MoodRules, MoraleGain, Predator, Rust, SkillGain, SkillRust, Training,
};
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
        let mut training = Training::new(profile, self.combat.0);
        if self.in_wave(2) {
            training.open_ledger();
        }
        let skills: Vec<_> = training
            .skills
            .keys()
            .map(|skill| (skill.clone(), training.level(skill)))
            .collect();
        self.training = Some(training);
        // A mod can set the world option of BN.
        let option = self.map.catalog().options().text("SKILL_RUST");
        if let Some(mode) = option.and_then(SkillRust::from_option) {
            if self.in_wave(super::gates::SM_EXERCISE) {
                self.set_skill_rust(mode)?;
            }
        }
        // BN records each starting skill once, with its level.
        for (skill, level) in skills {
            if level > 0 {
                self.happened(Happening::SkillLevel { skill, level });
            }
        }
        // Goals that the starting skills meet stand on the list without a
        // notice: a save made before the first action could not hold one.
        self.news.clear();
        Ok(())
    }

    pub fn training(&self) -> Option<&Training> {
        self.training.as_ref()
    }

    /// Keep the current rank and exercise when pausing or resuming practice.
    pub fn toggle_skill_training(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.scenario_origin().is_some()
                && self.hp > 0
                && self.controlled_companion().is_none(),
            "no survivor training here"
        );
        ensure!(
            self.map
                .catalog()
                .character_catalog()?
                .skills
                .contains_key(id),
            "unknown skill"
        );
        let training = self.training.as_mut().context("training unavailable")?;
        if !training.disabled_training.remove(id) {
            ensure!(
                training.disabled_training.len() < 4096,
                "too many disabled skills"
            );
            training.disabled_training.insert(id.to_owned());
        }
        Ok(())
    }

    pub fn practice(&mut self, skill: &str, amount: u32, cap: u8) -> u32 {
        #[cfg(feature = "lua")]
        if self.lua_session.as_ref().is_some_and(|s| s.no_practice) {
            return 0;
        }
        let new_rule = self.in_wave(super::gates::COMBAT_WEAPON_PRACTICE);
        let predator = new_rule.then(|| {
            let has = |flag| self.mutations().any(|m| m.traits.flags.contains(flag));
            Predator {
                two: has("PRED2"),
                three: has("PRED3"),
                four: has("PRED4"),
            }
        });
        let focus = self.effective_focus();
        let Some(training) = &mut self.training else {
            return 0;
        };
        // A further skill would make a save that cannot be read again.
        if new_rule && training.skills.len() >= 4096 && !training.skills.contains_key(skill) {
            return 0;
        }
        let before = training.level(skill);
        let earned = training.gain_with_focus(skill, amount, cap, predator, focus);
        training.practiced_at(skill, self.elapsed_moves / u64::from(MOVES_PER_TURN));
        let level = training.level(skill);
        if new_rule && level > before {
            training.gains.push(SkillGain {
                skill: skill.to_owned(),
                level,
                trivial: level > cap,
            });
        }
        if skill == "melee" {
            self.survivor.as_mut().expect("training survivor").melee = level;
        }
        self.gained_level(skill, before, level);
        earned
    }

    /// Finish a skill selected from the teacher's offers. BN train_finish
    /// calls SkillLevel::train directly, without another practice roll,
    /// focus drain, practice timestamp update or time charge.
    pub fn finish_skill_lesson(&mut self, skill: &str, initial_level: u8) -> Result<u32> {
        ensure!(self.hp > 0, "the survivor is dead");
        let training = self.training.as_mut().context("training disabled")?;
        ensure!(
            !skill.trim().is_empty()
                && skill.len() <= 128
                && !skill.chars().any(char::is_control)
                && skill != "weapon"
                && (training.skills.len() < 4096 || training.skills.contains_key(skill)),
            "invalid lesson skill"
        );
        ensure!(
            initial_level < 10 && training.level(skill) == initial_level,
            "lesson skill level changed or at maximum"
        );
        let earned = Training::lesson_award(initial_level, training.recovery_target(skill));
        training.experience = training
            .experience
            .checked_add(u64::from(earned))
            .context("skill XP overflow")?;
        training.apply_exercise(skill, earned);
        let level = training.level(skill);
        if skill == "melee" {
            self.survivor.as_mut().expect("training survivor").melee = level;
        }
        self.gained_level(skill, initial_level, level);
        Ok(earned)
    }

    /// BN `set_skill_level`, for scripts: the level without its practice.
    #[cfg(feature = "lua")]
    pub(in crate::world) fn set_skill_level(&mut self, skill: &str, level: u8) -> Result<()> {
        let training = self.training.as_mut().context("training disabled")?;
        ensure!(
            !skill.trim().is_empty()
                && skill.len() <= 128
                && !skill.chars().any(char::is_control)
                && skill != "weapon"
                && (training.skills.len() < 4096 || training.skills.contains_key(skill)),
            "invalid skill"
        );
        let before = training.level(skill);
        training.skills.insert(skill.into(), level);
        training.practice.remove(skill);
        training.update_recovery(skill);
        if skill == "melee" {
            self.survivor.as_mut().expect("training survivor").melee = level;
        }
        self.gained_level(skill, before, level);
        Ok(())
    }

    /// One record for every level gained, as BN's practice sends them.
    fn gained_level(&mut self, skill: &str, before: u8, after: u8) {
        for level in before..after {
            self.happened(Happening::SkillLevel {
                skill: skill.to_owned(),
                level: level + 1,
            });
        }
    }

    pub fn adjust_morale(&mut self, points: i16) {
        if let Some(training) = &mut self.training {
            training.adjust_morale(points);
        }
    }

    /// Character::add_morale. Games before wave 2 have no ledger, so the
    /// entry is checked but changes nothing. A snapshot from before the first
    /// move must equal the start of the game, so an entry needs a later time.
    pub fn add_morale(&mut self, gain: &MoraleGain<'_>) -> Result<()> {
        gain.check(self.map.catalog())?;
        if let Some(training) = &mut self.training {
            ensure!(
                self.elapsed_moves > 0 || !training.has_ledger(),
                "a mood entry needs a game that has begun"
            );
            training.add_morale(gain);
        }
        Ok(())
    }

    /// Character::rem_morale: remove all ledger entries of `kind`.
    pub fn remove_morale(&mut self, kind: &str) {
        if let Some(training) = &mut self.training {
            training.remove_morale(kind);
        }
    }

    /// Whether the mood of a saved game can follow from the start of this one.
    pub(super) fn check_mood(
        &self,
        saved: &Training,
        initial: &Training,
        elapsed: u64,
        ailments: Option<&SavedAilments>,
        filtered: bool,
    ) -> Result<()> {
        let rules = MoodRules {
            data: self.map.catalog(),
            minutes: self.taste_minutes(elapsed),
            turns: elapsed / u64::from(MOVES_PER_TURN),
            moved: elapsed > 0,
            fungicide: self.fungal_infections_enabled(),
            pet_play: self.native_pet_play_enabled(),
            doses: ailments.map(|saved| saved.doses().collect()),
            purged: if filtered {
                &super::bionics::FILTERED
            } else {
                &[]
            },
        };
        if let Some(valid) = saved.mood_follows(initial, &rules) {
            ensure!(valid, "invalid mood entries");
            return Ok(());
        }
        ensure!(
            saved.valid_pet_play(initial, rules.minutes, rules.pet_play, elapsed),
            "invalid pet play morale"
        );
        ensure!(
            saved.valid_taste(initial, rules.minutes, rules.fungicide, rules.moved),
            "invalid fungicide morale"
        );
        Ok(())
    }

    /// A mutation can give or take a temper after the start.
    fn follow_temper(&mut self) {
        if !self.training.as_ref().is_some_and(Training::has_ledger) {
            return;
        }
        let tempers = Ledger::TEMPERS.map(|id| match self.mutations {
            Some(_) => self.has_mutation(id),
            None => self.training.as_ref().is_some_and(|t| t.has_trait(id)),
        });
        if let Some(training) = &mut self.training {
            training.follow_temper(tempers);
        }
    }

    pub fn skill(&self, id: &str) -> u8 {
        self.training().map_or(0, |t| t.level(id))
    }

    /// Bonus from BN `skill_boost` records (`StatsThroughSkills`).
    pub(in crate::world) fn skill_boost_bonus(&self, stat: crate::character::GrowableStat) -> i32 {
        if !self.in_wave(super::gates::SKILL_BOOST_MOD) || !self.map.catalog().has_skill_boosts() {
            return 0;
        }
        let key = match stat {
            crate::character::GrowableStat::Strength => "str",
            crate::character::GrowableStat::Dexterity => "dex",
            crate::character::GrowableStat::Intelligence => "int",
            crate::character::GrowableStat::Perception => "per",
        };
        let Some(boost) = self.map.catalog().skill_boost(key) else {
            return 0;
        };
        if self.training.is_none() {
            return 0;
        }
        let total: i32 = boost
            .skills
            .iter()
            .map(|id| i32::from(self.skill(id)))
            .sum();
        boost.calc_bonus(total)
    }

    pub fn perception(&self) -> u8 {
        let base = self.training().map_or(8, |t| t.stats.perception);
        let base = self
            .mutation_modifiers()
            .perception
            .apply(base, self.stat_limit(40));
        #[cfg(feature = "lua")]
        let base = self.rpg_attribute(base, 3);
        (i32::from(base)
            + self.implant_stat("PER")
            + self.radiation_stat_mods().perception
            + self.relic_stat("PERCEPTION", base)
            + self.native_bonus(|e| e.perception)
            + self.addiction_stat_penalties()[2]
            + i32::from(self.stat_growth_bonus(crate::character::GrowableStat::Perception))
            + self.skill_boost_bonus(crate::character::GrowableStat::Perception)
            + self.spell_bonus(|r| r.perception))
        .clamp(1, self.stat_limit(20).into()) as u8
    }

    fn rust_rules(&self, training: &Training) -> Rust {
        let has = |flag| self.mutations().any(|m| m.traits.flags.contains(flag));
        let predator = has("PRED2") || has("PRED3") || has("PRED4");
        let factor: f32 = self
            .mutations()
            .map(|m| m.traits.values.skill_rust_multiplier)
            .product();
        // BN checks for strictly more than the trigger cost before each
        // skill. A payment can exhaust protection partway through the list.
        let trigger = self.memory_coprocessor().map(|b| u64::from(b.trigger_j));
        let coprocessor_saves = match trigger {
            Some(0) if self.bionic_power_j() > 0 => u64::MAX,
            Some(cost) if cost > 0 => self.bionic_power_j().saturating_sub(1) / cost,
            _ => 0,
        };
        let base = crate::character::rust_rate(training.rust_mode(), training.stats.intelligence);
        Rust {
            rate: (base as f32 * factor).max(0.) as u32,
            coprocessor_saves,
            predator,
        }
    }

    /// End a long wait at the next skill check so later upkeep cannot
    /// consume the power that was available when the skill was protected.
    pub(super) fn until_memory_check(&self, moves: u32) -> u32 {
        if self.skill_rust_mode() == SkillRust::Off || self.memory_coprocessor().is_none() {
            return moves;
        }
        let training = self.training().expect("skill rust enabled");
        let turn = u64::from(MOVES_PER_TURN);
        let next = training.next_skill_rust(self.elapsed_moves / turn, &self.rust_rules(training));
        next.map_or(moves, |at| {
            (at.saturating_mul(turn) - self.elapsed_moves).min(u64::from(moves)) as u32
        })
    }

    /// BN `do_skill_rust` for the turns since `from`.
    fn rust_skills(&mut self, from: u64) {
        let Some(training) = self.training() else {
            return;
        };
        let rust = self.rust_rules(training);
        let trigger = self.memory_coprocessor().map(|b| u64::from(b.trigger_j));
        let to = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let training = self.training.as_mut().expect("checked training");
        let saves = training.rust(from, to, &rust);
        let melee = training.level("melee");
        if let Some(survivor) = self.survivor.as_mut() {
            survivor.melee = melee;
        }
        if let Some(cost) = trigger {
            self.drain_bionic_power_j(cost * u64::from(saves));
        }
    }

    /// Native saves may start part way through a calendar minute.
    pub(super) fn taste_minutes(&self, elapsed: u64) -> u64 {
        let phase = self.imported_effects.map_or(0, |e| e.phase() % 60);
        (elapsed / u64::from(MOVES_PER_TURN) + phase) / 60
    }

    pub(super) fn advance_training(&mut self, start: u64, result: Outcome) {
        self.ledger_clock = None;
        if self.training.is_none() || self.hp == 0 {
            return;
        }
        self.follow_temper();
        const TURN: u64 = MOVES_PER_TURN as u64;
        const MINUTE: u64 = 60 * TURN;
        let mut last_taste = self.taste_minutes(start);
        let mut last_turn = start / TURN;
        for minute in start / MINUTE..self.elapsed_moves / MINUTE {
            let now = self.taste_minutes((minute + 1) * MINUTE);
            let turn = (minute + 1) * 60;
            let training = self.training.as_mut().expect("training enabled");
            training.advance_taste(now - last_taste);
            training.advance_ledger(now - last_taste, turn - last_turn);
            last_taste = now;
            last_turn = turn;
            let fatigue = self.needs.as_ref().map_or(0, |n| n.fatigue);
            let pain = self.perceived_pain();
            self.training
                .as_mut()
                .expect("training enabled")
                .minute(fatigue, pain);
        }
        let now = self.taste_minutes(self.elapsed_moves);
        let turn = self.elapsed_moves / TURN;
        let rust_active = self.in_wave(super::gates::SM_EXERCISE)
            && self
                .training
                .as_ref()
                .is_some_and(|t| t.rust_mode() != crate::character::SkillRust::Off);
        let training = self.training.as_mut().expect("training enabled");
        training.advance_taste(now - last_taste);
        training.advance_ledger(now - last_taste, turn - last_turn);
        if rust_active {
            self.rust_skills(start / TURN);
        }
        match result {
            Outcome::Missed | Outcome::Hit | Outcome::Killed => {
                // Combat practice has its lessons in the blow itself.
                if !self.combat_practice_enabled() {
                    let points = match result {
                        Outcome::Missed => 4,
                        Outcome::Hit => 12,
                        _ => 20,
                    };
                    self.practice("melee", points, 10);
                }
                if result == Outcome::Killed {
                    self.adjust_morale(3);
                }
            }
            Outcome::Fired | Outcome::Misfire => {
                let gun = self.wielded_ranged().and_then(|g| {
                    let gun = self.map.catalog().gun_stats(g.weapon);
                    gun.or_else(|| self.ups_gun(g.weapon))
                });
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
            // A remedy practises by itself, and BN gives no morale for it.
            Outcome::Bandaged if self.dressing_care().is_none() => {
                self.practice("firstaid", 20, 8);
                self.adjust_morale(1);
            }
            // A meal of the diet rules has its own mood entries.
            Outcome::Consumed(item) if !self.diet_applies(item) => {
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{
        character::CharacterProfile, Calendar, Catalog, Dose, MapSpec, Point, Survivor, Wave,
    };

    /// A dose can begin after the clock of an action has moved and before
    /// the mood ledger counts that time. The ledger must not lose the time
    /// twice. Light a cigarette at that moment, count the action and compare
    /// the seconds left with those of a dose outside of any action.
    #[test]
    fn a_dose_during_an_action_keeps_its_whole_mood() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        let profile = CharacterProfile::valley(Survivor::new(&data), 0);
        w.enable_training(&profile).unwrap();
        let start = w.elapsed_moves;
        w.elapsed_moves += 100 * u64::from(MOVES_PER_TURN);
        let smoke = |w: &mut World<'_>| {
            w.take_dose(Dose {
                id: "cig",
                seconds: 1000,
                part: None,
                intensity: 1,
            })
            .unwrap();
        };
        let left = |w: &World<'_>| {
            let saved = serde_json::to_value(&w.training).unwrap();
            saved["ledger"]["drugs"][0]["seconds"].as_u64().unwrap()
        };
        let mut between = w.clone();
        smoke(&mut between);
        w.ledger_clock = Some(start);
        smoke(&mut w);
        w.advance_training(start, Outcome::Waited);
        assert_eq!(left(&w), left(&between));
    }

    /// Checks: `StatsThroughSkills` `skill_boost` records raise effective
    /// STR/DEX/INT/PER and HP (`+3 * str_boost`) according to BN's
    /// `floor((skill_total + offset) ^ power)` formula, and remain inactive on
    /// pre-gate release `0.233.0`. Why: `#223` — `skill_boost` records were
    /// completely ignored. How: load the shipped `StatsThroughSkills` mod,
    /// raise `melee` (4) + `bashing` (3) -> total 7 -> `floor(4^0.4) = 1` STR
    /// (`+3` HP adjustment), `dodge` 10 -> `floor(7^0.4) = 2` DEX, compare
    /// `Wave::CURRENT` vs `0.233.0`.
    #[test]
    fn stats_through_skills_boosts_effective_stats_and_hp() {
        let mods_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let data = crate::mods::ModIndex::discover(&mods_root)
            .unwrap()
            .resolve_existing(&["StatsThroughSkills"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let make = |wave: crate::Wave| {
            let spec: crate::MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                    .unwrap();
            let mut w =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            let survivor = Survivor::new(&data);
            w.set_survivor(survivor).unwrap();
            let profile = CharacterProfile::valley(survivor, 0);
            w.enable_training(&profile).unwrap();
            let skills = &mut w.training.as_mut().unwrap().skills;
            skills.insert("melee".into(), 4);
            skills.insert("bashing".into(), 3);
            skills.insert("dodge".into(), 10);
            skills.insert("electronics".into(), 6);
            skills.insert("gun".into(), 3);
            w
        };
        let boosted = make(crate::Wave::CURRENT);
        let eff = boosted.effective_attributes().unwrap();
        assert_eq!(eff.strength, 9); // 8 + floor((7 - 3)^0.4) = 8 + 1
        assert_eq!(eff.dexterity, 10); // 8 + floor((10 - 3)^0.4) = 8 + 2
        assert_eq!(eff.intelligence, 9); // 8 + floor((6 - 3)^0.4) = 8 + 1
        assert_eq!(eff.perception, 8); // 8 + 0 (total 3 + offset -3 == 0)
        assert_eq!(boosted.mutation_modifiers().hp_adjustment, 3);

        let old = make(crate::Wave::of_release("0.233.0").unwrap());
        let old_eff = old.effective_attributes().unwrap();
        assert_eq!(
            (
                old_eff.strength,
                old_eff.dexterity,
                old_eff.intelligence,
                old_eff.perception
            ),
            (8, 8, 8, 8)
        );
        assert_eq!(old.mutation_modifiers().hp_adjustment, 0);
    }
}
