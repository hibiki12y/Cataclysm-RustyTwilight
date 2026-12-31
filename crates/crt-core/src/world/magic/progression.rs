//! Spell XP is distinct from skill exercise. A successful first cast grants
//! level one, failed concentration still grants a fifth of normal casting XP.
use super::{Magic, Spell, SpellStatus, World};
use crate::BodyPart;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Progress {
    pub(super) xp: BTreeMap<String, u32>,
    pub(super) effects: Vec<SpellStatus>,
    pub(super) study_moves: BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SpellProgress {
    pub xp: u32,
    pub next: Option<u32>,
    pub difficulty: u8,
    pub skill: u8,
    pub failure_bps: u16,
}

const XP_BASE: f64 = 6200.;
const XP_SCALE: f64 = 0.146661;
const LEVEL_SHIFT: f64 = 62.5;

/// Inverse of BN's XP threshold. A normalized spell book already caps XP,
/// so activity validation can recover a level without loading a catalog.
pub(in crate::world) fn level_for_experience(xp: u32) -> u8 {
    ((f64::from(xp) + XP_BASE).ln() / XP_SCALE - LEVEL_SHIFT)
        .floor()
        .max(0.) as u8
}

pub(super) fn threshold(level: u8) -> u32 {
    if level == 0 {
        0
    } else {
        (((f64::from(level) + LEVEL_SHIFT) * XP_SCALE).exp().ceil() - XP_BASE) as u32
    }
}

impl Magic {
    pub(super) fn initialize_progression(&mut self) {
        self.progression = Some(Progress {
            xp: self
                .known
                .iter()
                .map(|(id, &level)| (id.clone(), threshold(level)))
                .collect(),
            effects: vec![],
            study_moves: BTreeMap::new(),
        });
    }
    pub(super) fn award(&mut self, spell: &Spell, amount: u32, success: bool) -> u32 {
        let Some(progress) = &mut self.progression else {
            return 0;
        };
        let level = self.known.get_mut(&spell.id).expect("learned spell");
        if *level >= spell.level_cap {
            return 0;
        }
        let xp = progress.xp.get_mut(&spell.id).expect("tracked spell");
        let before = *xp;
        *xp = if success && *level == 0 {
            threshold(1)
        } else {
            xp.saturating_add(amount).min(threshold(spell.level_cap))
        };
        while *level < spell.level_cap && *xp >= threshold(*level + 1) {
            *level += 1;
        }
        *xp - before
    }
}

impl World<'_> {
    pub fn spell_progression(&self) -> bool {
        self.magic.as_ref().is_some_and(|m| m.progression.is_some())
    }

    fn learning_bonus(&self, spell: &Spell) -> f64 {
        let rules = spell.rules.as_ref().expect("progression");
        let int = (f64::from(self.spell_intelligence()) - 8.) / 8.;
        1. + (int + f64::from(rules.difficulty) / 20. + f64::from(self.skill(&rules.skill)) / 10.)
            / 5.
    }

    pub fn spell_study_time(&self, id: &str) -> Option<u32> {
        let spell = self.spell(id)?;
        let state = self.magic.as_ref()?;
        if !spell.supported() {
            return None;
        }
        if let Some(rules) = &spell.rules {
            if !state.known.contains_key(id) {
                let moves = super::learning_moves(
                    rules.difficulty,
                    self.spell_intelligence(),
                    self.skill(&rules.skill),
                );
                return Some(self.elapsed_cost(moves));
            }
        }
        if self.book_practice_enabled() && state.known.contains_key(id) {
            return self.book_practice_moves(crate::SpellPracticeDuration::default());
        }
        Some(60_000)
    }

    pub fn spell_progress(&self, id: &str) -> Option<SpellProgress> {
        let state = self.magic.as_ref()?;
        let &level = state.known.get(id)?;
        let xp = *state.progression.as_ref()?.xp.get(id)?;
        let spell = self.spell(id)?;
        let rules = spell.rules.as_ref()?;
        Some(SpellProgress {
            xp,
            next: (level < spell.level_cap).then(|| threshold(level + 1)),
            difficulty: rules.difficulty,
            skill: self.skill(&rules.skill),
            failure_bps: (self.failure_chance(spell, level) * 10000.).round() as u16,
        })
    }

    pub(super) fn failure_chance(&self, spell: &Spell, level: u8) -> f64 {
        let Some(rules) = &spell.rules else { return 0. };
        if spell.flags.contains("NO_FAIL") {
            return 0.;
        }
        let s = self.spell_survivor().expect("magic survivor");
        let mut effective = 2 * (i32::from(level) - i32::from(rules.difficulty))
            + i32::from(self.skill(&rules.skill));
        for (scale, v) in [
            (spell.scale_int, self.spell_intelligence()),
            (spell.scale_dex, s.dexterity),
            (spell.scale_str, s.strength),
            (rules.scale_per, self.perception()),
        ] {
            if scale {
                effective += i32::from(v)
            }
        }
        if spell.flags.contains("PHYSICAL") && self.has_mutation("BRAWLER") {
            effective += 5;
        }
        if effective > 30 {
            return 0.;
        }
        if effective < 0 {
            return 1.;
        }
        let mut fail = (f64::from(effective - 30) / 30.).powi(2);
        if spell.flags.contains("SOMATIC") {
            let arms = self.clothing_encumbrance(BodyPart::ArmL)
                + self.clothing_encumbrance(BodyPart::ArmR);
            fail += f64::from(arms.saturating_sub(spell.arm_threshold)) / 200.;
        }
        if spell.flags.contains("CONCENTRATE") {
            fail *= 100. / f64::from(self.training().map_or(100, |t| t.focus.max(1)));
        }
        fail.clamp(0., 1.)
    }

    pub(super) fn cast_experience(&self, spell: &Spell) -> u32 {
        if spell.rules.is_none() {
            return 0;
        }
        let focus = self.effective_focus();
        (75. * self.learning_bonus(spell) * f64::from(focus) / 100.).round() as u32
    }

    /// Practice is incremental. An interrupted session keeps only the XP for
    /// seconds actually read, and can never grant a previously unknown spell.
    pub(super) fn practice_spell(&mut self, spell: &Spell, seconds: u64) {
        let rules = spell.rules.as_ref().expect("practice enabled");
        let per_turn = self.learning_bonus(spell) / 6.;
        let state = self.magic.as_mut().expect("magic enabled");
        let mut earned = 0;
        for _ in 0..seconds {
            let amount =
                per_turn.floor() as u32 + u32::from(state.rolls.uniform() < per_turn.fract());
            earned += state.award(spell, amount, false);
            if state.known[&spell.id] >= spell.level_cap {
                break;
            }
        }
        self.practice(&rules.skill, earned, rules.difficulty);
        self.learn_linked_spells(spell);
    }

    /// Match BN `spell_events::notify` (`src/magic/magic.cpp:2593-2610`):
    /// teach any `learn_spells` target once `spell` reaches its required level.
    pub(super) fn learn_linked_spells(&mut self, spell: &Spell) {
        if !self.in_wave(super::super::gates::SPELL_LEARN_SPELLS) {
            return;
        }
        let Some(entries) = spell.row()["learn_spells"].as_object() else {
            return;
        };
        let Some(new_level) = self
            .magic
            .as_ref()
            .and_then(|m| m.known.get(&spell.id).copied())
        else {
            return;
        };
        let unlock: Vec<String> = entries
            .iter()
            .filter_map(|(id, req)| {
                let req = u8::try_from(req.as_u64()?).ok()?;
                (new_level >= req && self.spell(id).is_some()).then(|| id.clone())
            })
            .collect();
        let Some(magic) = self.magic.as_mut() else {
            return;
        };
        for id in unlock {
            if magic.known.contains_key(&id) {
                continue;
            }
            magic.known.insert(id.clone(), 0);
            if let Some(progress) = magic.progression.as_mut() {
                progress.xp.entry(id).or_insert(0);
            }
        }
    }

    pub(super) fn validate_progress(
        &self,
        s: &Magic,
        known: &BTreeMap<String, u8>,
        taught: Option<&BTreeMap<String, u32>>,
    ) -> Result<()> {
        let initial = self.magic.as_ref().expect("magic");
        ensure!(
            s.progression.is_some() == initial.progression.is_some(),
            "changed spell progression"
        );
        let Some(p) = &s.progression else {
            ensure!(s.known == *known, "changed spell book");
            return Ok(());
        };
        ensure!(
            p.xp.len() == known.len() && s.known.len() == known.len(),
            "changed learned spells"
        );
        ensure!(
            p.study_moves.keys().eq(s.studied.keys())
                && p.study_moves.values().all(|&n| n > 0)
                && p.study_moves.values().map(|&n| u64::from(n)).sum::<u64>() <= self.elapsed_moves,
            "invalid study duration"
        );
        for (id, &base) in known {
            let spell = self.spell(id).context("unknown spell")?;
            let &level = s.known.get(id).context("missing spell")?;
            let &xp = p.xp.get(id).context("missing spell XP")?;
            ensure!(
                level >= base
                    && level <= spell.level_cap
                    && xp >= threshold(level)
                    && if level == spell.level_cap {
                        xp == threshold(level) || taught.and_then(|map| map.get(id)) == Some(&xp)
                    } else {
                        xp < threshold(level + 1)
                    },
                "spell level does not match experience"
            );
            let start = initial
                .progression
                .as_ref()
                .and_then(|m| m.xp.get(id))
                .copied()
                .unwrap_or(0);
            ensure!(xp >= start, "lost initial spell experience");
            if level > base || xp > start {
                ensure!(self.elapsed_moves > 0, "spell experience before play")
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Survivor};
    use serde_json::json;

    /// Checks: `SPELL.learn_spells` unlocks linked spells at level 0 once the
    /// prerequisite spell reaches the required level, survives snapshot
    /// save/reload, and stays inactive on pre-gate `0.236.0`. Why: `#319`.
    /// How: award XP to `prereq_spell` (`learn_spells: { linked_spell: 2 }`)
    /// at level 1 and level 2, then round-trip through `snapshot()`.
    #[test]
    fn spell_learn_spells_unlocks_linked_spell_at_required_level() -> Result<()> {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"SPELL","id":"linked_spell","name":"Linked","description":"x","effect":"target_attack","energy_source":"MANA","damage_type":"bash","valid_targets":["hostile"],"max_level":5,"min_damage":1,"max_damage":5,"min_range":1,"max_range":3,"base_energy_cost":10,"final_energy_cost":10,"base_casting_time":100,"final_casting_time":100,"difficulty":1,"skill":"spellcraft"},
                {"type":"SPELL","id":"prereq_spell","name":"Prereq","description":"x","effect":"target_attack","energy_source":"MANA","damage_type":"bash","valid_targets":["hostile"],"max_level":5,"min_damage":1,"max_damage":5,"min_range":1,"max_range":3,"base_energy_cost":10,"final_energy_cost":10,"base_casting_time":100,"final_casting_time":100,"difficulty":1,"skill":"spellcraft","learn_spells":{"linked_spell":2}}
            ])
            .to_string(),
        )?;
        let make = |wave| -> Result<World<'_>> {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
            let mut w = World::new(spec.build(&data)?, Point { x: 0, y: 0 })?;
            w.enable_wave(wave)?;
            w.set_survivor(Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_combat()?;
            w.enable_magic(8, &[("prereq_spell", 0)])?;
            w.magic.as_mut().unwrap().initialize_progression();
            Ok(w)
        };
        let prereq = data.spell("prereq_spell").unwrap();
        let mut w = make(crate::Wave::CURRENT)?;
        w.magic.as_mut().unwrap().award(prereq, threshold(1), false);
        w.learn_linked_spells(prereq);
        assert_eq!(w.learned_spell_level("linked_spell"), None);

        let need = threshold(2) - threshold(1);
        w.magic.as_mut().unwrap().award(prereq, need, false);
        w.learn_linked_spells(prereq);
        assert_eq!(w.learned_spell_level("linked_spell"), Some(0));

        w.advance_time(100)?;
        let snap = w.snapshot()?;
        let mut reloaded = make(crate::Wave::CURRENT)?;
        reloaded.restore_snapshot(&snap, |_| unreachable!())?;
        assert_eq!(reloaded.learned_spell_level("linked_spell"), Some(0));

        let mut old = make(crate::Wave::of_release("0.236.0").unwrap())?;
        old.magic
            .as_mut()
            .unwrap()
            .award(prereq, threshold(2), false);
        old.learn_linked_spells(prereq);
        assert_eq!(old.learned_spell_level("linked_spell"), None);
        Ok(())
    }
}
