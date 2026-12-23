//! What tiredness and sleep debt do to a survivor who is awake: BN
//! `check_needs_extremes` on each five-minute mark and `suffer_without_sleep`
//! each second.

use super::{stream, Suffering};
use crate::{
    random::Random,
    world::{
        ailments::Dose,
        sleep::{between, one_in, Drowse, DEBT_EFFECT},
        World,
    },
    CombatCondition, Side,
};

pub(super) const SYMPTOMS: Suffering = Suffering {
    name: "without_sleep",
    wave: crate::world::gates::SM_SLEEP,
    applies: |w| w.sleep_rules() && w.debt_felt() >= DEBT_EFFECT as i32 && !w.meth(),
    act: |w, _, rolls| w.debt_symptoms(rolls),
};

/// The hourly penalty of a debt: added fatigue, the health change with its
/// floor, and the chance of one in n that the health change happens.
fn hourly(debt: i32) -> (i32, Option<(i16, i16, i32)>) {
    match debt {
        ..=2879 => (0, None),
        2880..=4319 => (1, None),
        4320..=5759 => (5, None),
        5760..=7199 => (10, Some((2, -20, 5))),
        7200..=8639 => (40, Some((5, -50, 1))),
        _ => (0, None),
    }
}

/// The chances of one in n for the nap and the collapse of the hour. BN
/// computes in single precision.
fn chances(debt: i32, perception: i32) -> (i32, Option<i32>) {
    let p = debt as f32 / 8640.0;
    let nap = ((1.0 - p) * 75.0 + perception as f32) as i32;
    let collapse = match debt {
        8640.. => Some(0),
        7200.. => Some(((1.0 - p) * 100.0) as i32 + perception),
        _ => None,
    };
    (nap, collapse)
}

impl World<'_> {
    fn force_sleep(&mut self, seconds: u32, cause: Drowse) {
        if self.effect_refuses("sleep") {
            return;
        }
        let second = self.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
        let n = self.needs.as_mut().expect("needs");
        if let Some(state) = &mut n.effect_symptoms {
            state.add_forced_sleep(seconds, second);
            n.sleep.force(cause);
        }
    }

    /// The part of the five-minute update that comes before fatigue grows.
    /// `calendar` is the second of the tick on the calendar.
    pub(in crate::world) fn exhaustion_tick(&mut self, calendar: u64) {
        if !self.sleep_rules() || self.in_sleep_state() || self.passed_out() {
            return;
        }
        let seed = self.environment.as_ref().expect("climate").seed;
        let mut rolls = stream(seed, "exhaustion", calendar);
        // Every mark counts once, also for an import that starts between two.
        let every = |period: u64| calendar / period != calendar.saturating_sub(300) / period;
        let fatigue = self.needs().expect("needs").fatigue;
        if fatigue >= 1000 {
            self.needs.as_mut().expect("needs").fatigue -= 10;
            self.force_sleep(10 * 3600, Drowse::Exhausted);
        }
        let fatigue = self.needs().expect("needs").fatigue;
        if fatigue >= 383 && !self.passed_out() {
            if every(1800) {
                let started = matches!(
                    self.take_dose(Dose {
                        id: "lack_sleep",
                        seconds: 1801,
                        part: None,
                        intensity: 0,
                    }),
                    Ok(crate::world::ailments::DoseOutcome::Started)
                );
                if started {
                    self.needs.as_mut().expect("needs").live.yawned = true;
                }
            }
            let base = match fatigue {
                700.. => Some(50),
                575.. => Some(100),
                _ => None,
            };
            let born = self.training().map_or(8, |t| t.stats.intelligence);
            let intelligence = i32::from(self.effective_intelligence(born));
            if base.is_some_and(|base| one_in(&mut rolls, base + intelligence)) {
                self.force_sleep(30, Drowse::Nap);
            }
        }
        let debt = self.needs().expect("needs").sleep_deprivation;
        if self.passed_out()
            || debt < DEBT_EFFECT as i32
            || !every(3600)
            || self.meth() && debt < 8640
        {
            return;
        }
        let (fatigue, health) = hourly(debt);
        let n = self.needs.as_mut().expect("needs");
        n.fatigue = n.fatigue.saturating_add(fatigue);
        if let (Some((amount, floor, chance)), Some(state)) = (health, &mut n.effect_symptoms) {
            if one_in(&mut rolls, chance) {
                state.lower_health_target(amount, floor);
            }
        }
        let (nap, collapse) = chances(debt, i32::from(self.perception()));
        if one_in(&mut rolls, nap) {
            self.force_sleep(30, Drowse::Nap);
        }
        if collapse.is_some_and(|n| n == 0 || one_in(&mut rolls, n)) {
            let n = self.needs.as_mut().expect("needs");
            n.fatigue = n.fatigue.max(575);
            self.force_sleep(20 * 3600, Drowse::Collapse);
        }
    }

    /// The debt as the body feels it: nothing while resting, less on a
    /// stimulant.
    fn debt_felt(&self) -> i32 {
        if self.in_sleep_state() || self.passed_out() {
            return 0;
        }
        self.needs()
            .map_or(0, |n| n.sleep_deprivation - 50 * n.stimulant.clamp(0, 1000))
    }

    fn hurt_by_tiredness(&mut self, amount: i32) {
        if !self.has_mutation("NOPAIN") {
            self.spell_pain(-i64::from(amount));
        }
    }

    fn lose_moves(&mut self, moves: i32) {
        let n = self.needs.as_mut().expect("needs");
        n.live.lost_moves = n.live.lost_moves.saturating_add(moves as u32);
    }

    fn drowsy_dose(&mut self, id: &str, seconds: i32) {
        // A catalog without the effect or a survivor who resists it.
        let _ = self.take_dose(Dose {
            id,
            seconds: seconds as u32,
            part: None,
            intensity: 0,
        });
    }

    fn debt_symptoms(&mut self, mut rolls: Random) {
        let felt = self.debt_felt();
        let second = self.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
        // BN: one in 50 minutes a sign that the survivor owes sleep.
        if one_in(&mut rolls, 3000) {
            let sign = between(&mut rolls, 1, 4) as u8;
            self.needs.as_mut().expect("needs").live.drowsy = Some(sign);
        }
        if felt >= 4320 {
            if one_in(&mut rolls, 4500) {
                self.lose_moves(10);
            }
            if one_in(&mut rolls, 6000) {
                self.hurt_by_tiredness(2);
            }
            if one_in(&mut rolls, 9000) && !self.native_modifier_active_at("visuals", second) {
                let seconds = between(&mut rolls, 60, 300);
                self.drowsy_dose("visuals", seconds);
            }
        }
        if felt >= 5760 {
            if one_in(&mut rolls, 4500) {
                let moves = between(&mut rolls, 20, 80);
                self.lose_moves(moves);
            }
            if one_in(&mut rolls, 7500) {
                let pain = between(&mut rolls, 2, 10);
                self.hurt_by_tiredness(pain);
            }
            if one_in(&mut rolls, 18000) {
                let pain = between(&mut rolls, 10, 25);
                self.hurt_by_tiredness(pain);
            }
        }
        if felt >= 7200 {
            let nauseous = self
                .needs()
                .and_then(|n| n.infestation)
                .is_some_and(|p| p.nausea_seconds > 0);
            if one_in(&mut rolls, 30000) && !nauseous {
                self.hurt_by_tiredness(5);
                let seconds = between(&mut rolls, 300, 1800).min(900) as u16;
                if !self.has_mutation("STRONGSTOMACH") {
                    if let Some(p) = self.needs.as_mut().and_then(|n| n.infestation.as_mut()) {
                        p.nausea_seconds = seconds;
                    }
                }
            }
            if one_in(&mut rolls, 18000) {
                let seconds = between(&mut rolls, 300, 3600);
                self.drowsy_dose("hallu", seconds);
            }
            if !self.native_modifier_active_at("shakes", second) {
                if one_in(&mut rolls, 25500) {
                    self.drowsy_dose("shakes", 900);
                }
            } else if one_in(&mut rolls, 75) {
                self.lose_moves(10);
                let braced = self.has_mutation("LEG_TENT_BRACE") && self.bare_feet();
                let standing = !self.downed_at(self.elapsed_moves);
                if self.combat_effects_enabled() && standing && !braced && one_in(&mut rolls, 10) {
                    let seconds = between(&mut rolls, 3, 10) as u16;
                    self.inflict(CombatCondition::Downed, self.elapsed_moves, seconds);
                }
            }
        }
    }

    fn bare_feet(&self) -> bool {
        !self.worn_armor_ids().any(|id| {
            self.instance(id)
                .and_then(|i| self.armor_stats(i.kind))
                .is_some_and(|stats| {
                    stats.covers_foot(Side::Left) || stats.covers_foot(Side::Right)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{chances, hourly, stream};
    use crate::{Calendar, Catalog, MapSpec, Point, Survivor, World};
    use std::path::Path;

    /// The symptoms of a debt of 7200 minutes: over many seconds each of pain,
    /// lost moves, nausea, visuals, hallucinations and shakes comes, and a
    /// strong stomach keeps the nausea away. The test calls the rule once a
    /// second with the stream of that second.
    #[test]
    fn a_great_debt_brings_every_symptom() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        for (traits, sick) in [(&[][..], true), (&["STRONGSTOMACH"][..], false)] {
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                    .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(crate::Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            if !traits.is_empty() {
                w.enable_mutations(traits).unwrap();
            }
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.needs.as_mut().unwrap().sleep_deprivation = 7200;
            for second in 0..200_000 {
                w.debt_symptoms(stream(42, "without_sleep", second));
            }
            assert!(w.perceived_pain() > 0);
            let n = w.needs().unwrap();
            assert!(n.live.lost_moves > 0);
            assert_eq!(n.infestation.unwrap().nausea_seconds > 0, sick);
            for id in ["visuals", "hallu", "shakes"] {
                assert!(w.native_modifiers().any(|m| m.id == id), "{id}");
            }
        }
    }

    /// From two days of debt come BN's four signs of it, rubbing the eyes
    /// among them, one in 3000 seconds. The test calls the rule once a second
    /// and collects the signs that the client is told of.
    #[test]
    fn a_small_debt_shows_its_signs() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        w.needs.as_mut().unwrap().sleep_deprivation = 2880;
        let mut signs = std::collections::BTreeSet::new();
        for second in 0..100_000 {
            w.debt_symptoms(stream(42, "without_sleep", second));
            signs.extend(w.take_body_news().drowsy);
        }
        assert_eq!(signs.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(w.perceived_pain(), 0);
    }

    /// The table of BN for each hour of debt at perception 8: fatigue added,
    /// and one in n for the nap and the collapse. Single precision gives 57
    /// and not 58 at 2880.
    #[test]
    fn the_hour_of_each_stage() {
        let row = |debt| (hourly(debt).0, chances(debt, 8));
        assert_eq!(row(2880), (1, (57, None)));
        assert_eq!(row(4320), (5, (45, None)));
        assert_eq!(row(5760), (10, (33, None)));
        assert_eq!(row(7200), (40, (20, Some(24))));
        assert_eq!(row(7920), (40, (14, Some(16))));
        assert_eq!(row(8640), (0, (8, Some(0))));
    }

    /// Trousers cover the legs and not the feet, so a survivor in jeans still
    /// braces with leg tentacles; boots end that.
    #[test]
    fn bare_feet_ignore_the_trousers() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        for (id, bare) in [("jeans", true), ("boots", false)] {
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                    .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            let item = data.item_kind(id).unwrap();
            let worn = w.give_starting_item(item).unwrap();
            if !w.worn_armor_ids().any(|i| i == worn) {
                w.toggle_instance(worn);
            }
            assert!(w.worn_armor_ids().any(|i| i == worn), "{id}");
            assert_eq!(w.bare_feet(), bare, "{id}");
        }
    }
}
